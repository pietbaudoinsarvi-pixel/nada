//! Unified Nada Yoga acoustic engine for Nada Shesha.
//!
//! Pure deterministic backend encoding:
//! - The complete 22-shruti 5-limit Just Intonation lattice (`SHRUTIS_22`)
//! - Dynamic context-aware `ShrutiResolver` (solves the comma pump via drone lock,
//!   directional *Arohana*/*Avarohana* pull, and local *Samvadi* 3:2 / 4:3 consistency)
//! - 7 canonical somatic resonance levels (`AscentLevel` 1..=7, zero-jargon Dutch UI labels)
//! - 4-phase macro sublimation form (`SadhanaPhase`: *Uit stilte* -> *Eerste pols* ->
//!   *Volle stroom* -> *Terug naar rust*) and exact 3-fold `TihaiSolver`
//! - Seamless offline `render_tanpura_loop` powered by `AdharaShadjaEngine`

mod hiphop;

use crate::Frame;
use crate::arranger::{VormBoog, arrange_project};
use crate::devices::tanpura::{AdharaShadjaEngine, TanpuraParams, TanpuraTuning};
use crate::project::{Clip, Device, NoteClip, Project, Section, Setting, TidePoint, Track};
use crate::rigs::device;
use crate::room_band::{RoomFeel, apply_kamerband};
use crate::songkits::{InfluenceLayers, SongKitId, blend_songkits};

/// Exact Syntonic Comma (*Pramana Shruti*): `81 / 80` = `21.5063` cents.
pub const SYNTONIC_COMMA_CENTS: f64 = 21.506_289_596_714_82;
/// Exact Pythagorean Limma (*Poorna Shruti*): `256 / 243` = `90.2250` cents.
pub const PYTHAGOREAN_LIMMA_CENTS: f64 = 90.224_995_673_062_86;
/// Exact Just Chromatic Semitone (*Nyuna Shruti*): `25 / 24` = `70.6724` cents.
pub const NYUNA_SHRUTI_CENTS: f64 = 70.672_426_864_281_3;

pub const TUNING_SLUGS: [&str; 3] = ["12tet", "22_shruti", "just_5"];
pub const RAGA_SLUGS: [&str; 7] = [
    "bhairav",
    "malkauns",
    "bhimpalasi",
    "desh",
    "yaman",
    "marwa",
    "bhoopali",
];
pub const TANPURA_STRINGS: [&str; 3] = ["sa_pa", "sa_ma", "sa_ni"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shruti {
    /// 1-based shruti index (`1..=22`).
    pub index: u8,
    /// Hindustani swara token (`Sa`, `r1`, `r2`, ..., `N2`).
    pub swara: &'static str,
    /// Exact 5-limit rational numerator.
    pub num: u32,
    /// Exact 5-limit rational denominator.
    pub den: u32,
    /// Nearest 12-TET semitone above `Sa` (`0..=11`).
    pub semitone: u8,
}

impl Shruti {
    pub fn ratio(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    pub fn cents(self) -> f64 {
        1200.0 * self.ratio().log2()
    }

    /// Deviation in cents from nearest 12-TET semitone (`-20..+20` cents).
    pub fn delta_12tet_cents(self) -> f64 {
        self.cents() - f64::from(self.semitone) * 100.0
    }
}

/// Complete 22-shruti 5-limit Just Intonation lattice anchored at `Sa = 1/1`.
pub const SHRUTIS_22: [Shruti; 22] = [
    Shruti {
        index: 1,
        swara: "Sa",
        num: 1,
        den: 1,
        semitone: 0,
    },
    Shruti {
        index: 2,
        swara: "r1",
        num: 256,
        den: 243,
        semitone: 1,
    },
    Shruti {
        index: 3,
        swara: "r2",
        num: 16,
        den: 15,
        semitone: 1,
    },
    Shruti {
        index: 4,
        swara: "R1",
        num: 10,
        den: 9,
        semitone: 2,
    },
    Shruti {
        index: 5,
        swara: "R2",
        num: 9,
        den: 8,
        semitone: 2,
    },
    Shruti {
        index: 6,
        swara: "g1",
        num: 32,
        den: 27,
        semitone: 3,
    },
    Shruti {
        index: 7,
        swara: "g2",
        num: 6,
        den: 5,
        semitone: 3,
    },
    Shruti {
        index: 8,
        swara: "G1",
        num: 5,
        den: 4,
        semitone: 4,
    },
    Shruti {
        index: 9,
        swara: "G2",
        num: 81,
        den: 64,
        semitone: 4,
    },
    Shruti {
        index: 10,
        swara: "M1",
        num: 4,
        den: 3,
        semitone: 5,
    },
    Shruti {
        index: 11,
        swara: "M2",
        num: 27,
        den: 20,
        semitone: 5,
    },
    Shruti {
        index: 12,
        swara: "m1",
        num: 45,
        den: 32,
        semitone: 6,
    },
    Shruti {
        index: 13,
        swara: "m2",
        num: 729,
        den: 512,
        semitone: 6,
    },
    Shruti {
        index: 14,
        swara: "Pa",
        num: 3,
        den: 2,
        semitone: 7,
    },
    Shruti {
        index: 15,
        swara: "d1",
        num: 128,
        den: 81,
        semitone: 8,
    },
    Shruti {
        index: 16,
        swara: "d2",
        num: 8,
        den: 5,
        semitone: 8,
    },
    Shruti {
        index: 17,
        swara: "D1",
        num: 5,
        den: 3,
        semitone: 9,
    },
    Shruti {
        index: 18,
        swara: "D2",
        num: 27,
        den: 16,
        semitone: 9,
    },
    Shruti {
        index: 19,
        swara: "n1",
        num: 16,
        den: 9,
        semitone: 10,
    },
    Shruti {
        index: 20,
        swara: "n2",
        num: 9,
        den: 5,
        semitone: 10,
    },
    Shruti {
        index: 21,
        swara: "N1",
        num: 15,
        den: 8,
        semitone: 11,
    },
    Shruti {
        index: 22,
        swara: "N2",
        num: 243,
        den: 128,
        semitone: 11,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TuningSystem {
    #[default]
    TwelveTet,
    Shruti22,
    Just5,
}

impl TuningSystem {
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "12tet" | "12_tet" | "equal" => Some(Self::TwelveTet),
            "22_shruti" | "shruti22" | "shruti" | "reine_klank" => Some(Self::Shruti22),
            "just_5" | "just5" | "just" => Some(Self::Just5),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::TwelveTet => "12tet",
            Self::Shruti22 => "22_shruti",
            Self::Just5 => "just_5",
        }
    }

    pub fn is_pure(self) -> bool {
        !matches!(self, Self::TwelveTet)
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::TwelveTet => "Standaard",
            Self::Shruti22 | Self::Just5 => "Reine klank",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MelodicDir {
    Asc,
    Desc,
    Static,
}

impl MelodicDir {
    pub fn between(previous: Option<u8>, pitch: u8) -> Self {
        match previous {
            Some(previous) if pitch > previous => Self::Asc,
            Some(previous) if pitch < previous => Self::Desc,
            _ => Self::Static,
        }
    }
}

/// Seven canonical somatic resonance archetypes from grounded weight to pure stillness.
///
/// Frontend UI exposes ONLY the plain-Dutch zero-jargon labels (`label_nl` / `subtitle_nl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AscentLevel {
    VasteGrond = 0,
    VrijeStroming = 1,
    KrachtEnVuur = 2,
    WarmHart = 3,
    OpenStem = 4,
    HelderZicht = 5,
    StilleRuimte = 6,
}

impl AscentLevel {
    pub const ALL: [Self; 7] = [
        Self::VasteGrond,
        Self::VrijeStroming,
        Self::KrachtEnVuur,
        Self::WarmHart,
        Self::OpenStem,
        Self::HelderZicht,
        Self::StilleRuimte,
    ];

    pub fn from_unit(value: f64) -> Self {
        let clamped = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let idx = (clamped * 6.0).round() as usize;
        Self::ALL[idx.min(6)]
    }

    pub fn unit(self) -> f64 {
        (self as usize) as f64 / 6.0
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "bhairav" | "vaste_grond" | "grond" | "1" => Some(Self::VasteGrond),
            "malkauns" | "vrije_stroming" | "stroming" | "2" => Some(Self::VrijeStroming),
            "bhimpalasi" | "kracht_en_vuur" | "vuur" | "3" => Some(Self::KrachtEnVuur),
            "desh" | "warm_hart" | "hart" | "4" => Some(Self::WarmHart),
            "yaman" | "open_stem" | "stem" | "5" => Some(Self::OpenStem),
            "marwa" | "sohini" | "helder_zicht" | "zicht" | "6" => Some(Self::HelderZicht),
            "bhoopali" | "hamsadhwani" | "stille_ruimte" | "stilte" | "7" => {
                Some(Self::StilleRuimte)
            }
            _ => None,
        }
    }

    /// Canonical raga slug used in `project.toml` (`raga = "..."`).
    pub fn raga_slug(self) -> &'static str {
        match self {
            Self::VasteGrond => "bhairav",
            Self::VrijeStroming => "malkauns",
            Self::KrachtEnVuur => "bhimpalasi",
            Self::WarmHart => "desh",
            Self::OpenStem => "yaman",
            Self::HelderZicht => "marwa",
            Self::StilleRuimte => "bhoopali",
        }
    }

    /// Plain zero-jargon Dutch hardware label (2 to 3 words, zero em-dashes).
    pub fn label_nl(self) -> &'static str {
        match self {
            Self::VasteGrond => "Vaste grond",
            Self::VrijeStroming => "Vrije stroming",
            Self::KrachtEnVuur => "Kracht en vuur",
            Self::WarmHart => "Warm hart",
            Self::OpenStem => "Open stem",
            Self::HelderZicht => "Helder zicht",
            Self::StilleRuimte => "Stille ruimte",
        }
    }

    pub fn subtitle_nl(self) -> &'static str {
        match self {
            Self::VasteGrond => "Diepe grondtoon, zware rust en stevig fundament.",
            Self::VrijeStroming => "Warme golfbeweging met vloeiende glijtonen.",
            Self::KrachtEnVuur => "Heldere kern, gerichte puls en duidelijke spanning.",
            Self::WarmHart => "Brede reine samenklank met rustige ademruimte.",
            Self::OpenStem => "Zingend middenregister en transparante lijnen.",
            Self::HelderZicht => "Luchtige zweving met fijne, heldere boventonen.",
            Self::StilleRuimte => "Gewichtloze boventonen die uitmonden in stilte.",
        }
    }

    pub fn profile(self) -> AscentProfile {
        match self {
            Self::VasteGrond => AscentProfile {
                level: self,
                tanpura: TanpuraTuning::SaPa,
                // Bhairav: S r G M P d N (r1/r2, G1, M1, Pa, d1/d2, N1)
                arohana_semis: &[0, 1, 4, 5, 7, 8, 11],
                avarohana_semis: &[11, 8, 7, 5, 4, 1, 0],
                vadi_semi: 8,
                samvadi_semi: 1,
                nyasa_semis: &[0, 5, 7, 8],
                meend_ms: 260.0,
                andolan_hz: 0.85,
                andolan_cents: 18.0,
                jawari_openness: 0.54,
                centroid_hz: 440.0,
                breath_cycle_s: 10.0,
                silence_ratio: 0.25,
                preferred_light: 0.28,
                tala_beats: 12,
            },
            Self::VrijeStroming => AscentProfile {
                level: self,
                tanpura: TanpuraTuning::SaMa,
                // Malkauns: S g M d n (Pa omitted -> oceanic suspension)
                arohana_semis: &[0, 3, 5, 8, 10],
                avarohana_semis: &[10, 8, 5, 3, 0],
                vadi_semi: 5,
                samvadi_semi: 0,
                nyasa_semis: &[0, 5, 8],
                meend_ms: 360.0,
                andolan_hz: 0.78,
                andolan_cents: 20.0,
                jawari_openness: 0.50,
                centroid_hz: 680.0,
                breath_cycle_s: 10.0,
                silence_ratio: 0.34,
                preferred_light: 0.14,
                tala_beats: 10,
            },
            Self::KrachtEnVuur => AscentProfile {
                level: self,
                tanpura: TanpuraTuning::SaPa,
                // Bhimpalasi: Asc Audav (S g M P n), Desc Sampurna (n D P M g R S)
                arohana_semis: &[0, 3, 5, 7, 10],
                avarohana_semis: &[10, 9, 7, 5, 3, 2, 0],
                vadi_semi: 5,
                samvadi_semi: 0,
                nyasa_semis: &[0, 5, 7],
                meend_ms: 150.0,
                andolan_hz: 1.25,
                andolan_cents: 12.0,
                jawari_openness: 0.76,
                centroid_hz: 1450.0,
                breath_cycle_s: 8.0,
                silence_ratio: 0.28,
                preferred_light: 0.72,
                tala_beats: 16,
            },
            Self::WarmHart => AscentProfile {
                level: self,
                tanpura: TanpuraTuning::SaPa,
                // Desh: Asc S R M P N, Desc n D P M G R S
                arohana_semis: &[0, 2, 5, 7, 11],
                avarohana_semis: &[10, 9, 7, 5, 4, 2, 0],
                vadi_semi: 2,
                samvadi_semi: 7,
                nyasa_semis: &[0, 2, 4, 7],
                meend_ms: 210.0,
                andolan_hz: 0.95,
                andolan_cents: 11.0,
                jawari_openness: 0.70,
                centroid_hz: 1150.0,
                breath_cycle_s: 10.0,
                silence_ratio: 0.48,
                preferred_light: 0.56,
                tala_beats: 8,
            },
            Self::OpenStem => AscentProfile {
                level: self,
                tanpura: TanpuraTuning::SaPa,
                // Yaman: S R G m P D N (tivra Ma = 45/32)
                arohana_semis: &[0, 2, 4, 6, 7, 9, 11],
                avarohana_semis: &[11, 9, 7, 6, 4, 2, 0],
                vadi_semi: 4,
                samvadi_semi: 11,
                nyasa_semis: &[0, 4, 7, 11],
                meend_ms: 185.0,
                andolan_hz: 1.05,
                andolan_cents: 9.0,
                jawari_openness: 0.82,
                centroid_hz: 1750.0,
                breath_cycle_s: 10.0,
                silence_ratio: 0.62,
                preferred_light: 0.44,
                tala_beats: 7,
            },
            Self::HelderZicht => AscentProfile {
                level: self,
                tanpura: TanpuraTuning::SaNi,
                // Marwa/Sohini: S r G m D N (Pa omitted -> suspended altitude)
                arohana_semis: &[0, 1, 4, 6, 9, 11],
                avarohana_semis: &[11, 9, 6, 4, 1, 0],
                vadi_semi: 9,
                samvadi_semi: 4,
                nyasa_semis: &[0, 4, 9],
                meend_ms: 290.0,
                andolan_hz: 0.65,
                andolan_cents: 7.0,
                jawari_openness: 0.88,
                centroid_hz: 2450.0,
                breath_cycle_s: 11.0,
                silence_ratio: 0.78,
                preferred_light: 0.22,
                tala_beats: 7,
            },
            Self::StilleRuimte => AscentProfile {
                level: self,
                tanpura: TanpuraTuning::SaPa,
                // Bhoopali: S R G P D (zero semitones, lowest Tenney complexity)
                arohana_semis: &[0, 2, 4, 7, 9],
                avarohana_semis: &[9, 7, 4, 2, 0],
                vadi_semi: 4,
                samvadi_semi: 9,
                nyasa_semis: &[0, 4, 7],
                meend_ms: 420.0,
                andolan_hz: 0.50,
                andolan_cents: 4.0,
                jawari_openness: 0.42,
                centroid_hz: 3100.0,
                breath_cycle_s: 12.0,
                silence_ratio: 0.92,
                preferred_light: 0.85,
                tala_beats: 6,
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AscentProfile {
    pub level: AscentLevel,
    pub tanpura: TanpuraTuning,
    pub arohana_semis: &'static [u8],
    pub avarohana_semis: &'static [u8],
    pub vadi_semi: u8,
    pub samvadi_semi: u8,
    pub nyasa_semis: &'static [u8],
    pub meend_ms: f32,
    pub andolan_hz: f32,
    pub andolan_cents: f32,
    pub jawari_openness: f32,
    pub centroid_hz: f32,
    pub breath_cycle_s: f32,
    pub silence_ratio: f32,
    pub preferred_light: f64,
    pub tala_beats: u8,
}

/// The notes available to an arrangement at this beat, including a section's key change.
pub(crate) fn permits_pitch(project: &Project, beat: f64, pitch: u8) -> bool {
    let key = project.key_at(beat);
    let degree = (pitch + 12 - parse_tonic_pc(key)) % 12;
    if let Some(level) = project.raga.as_deref().and_then(AscentLevel::from_slug) {
        let scale = level.profile();
        scale.arohana_semis.contains(&degree) || scale.avarohana_semis.contains(&degree)
    } else {
        crate::masters_play::scale(key)
            .1
            .contains(&i32::from(degree))
    }
}

/// Pair of 22-shruti twins `(low, high)` for any 12-TET semitone `0..12`.
pub fn shruti_twins(semitone: u8) -> (Shruti, Shruti) {
    match semitone % 12 {
        0 => (SHRUTIS_22[0], SHRUTIS_22[0]),    // Sa 1/1
        1 => (SHRUTIS_22[1], SHRUTIS_22[2]),    // r1 256/243, r2 16/15
        2 => (SHRUTIS_22[3], SHRUTIS_22[4]),    // R1 10/9, R2 9/8
        3 => (SHRUTIS_22[5], SHRUTIS_22[6]),    // g1 32/27, g2 6/5
        4 => (SHRUTIS_22[7], SHRUTIS_22[8]),    // G1 5/4, G2 81/64
        5 => (SHRUTIS_22[9], SHRUTIS_22[10]),   // M1 4/3, M2 27/20
        6 => (SHRUTIS_22[11], SHRUTIS_22[12]),  // m1 45/32, m2 729/512
        7 => (SHRUTIS_22[13], SHRUTIS_22[13]),  // Pa 3/2
        8 => (SHRUTIS_22[14], SHRUTIS_22[15]),  // d1 128/81, d2 8/5
        9 => (SHRUTIS_22[16], SHRUTIS_22[17]),  // D1 5/3, D2 27/16
        10 => (SHRUTIS_22[18], SHRUTIS_22[19]), // n1 16/9, n2 9/5
        _ => (SHRUTIS_22[20], SHRUTIS_22[21]),  // N1 15/8, N2 243/128
    }
}

/// Zero-allocation compiled Shruti table for real-time audio rendering and live play.
#[derive(Clone, Copy, Debug)]
pub struct ShrutiResolver {
    pub tuning: TuningSystem,
    /// Tonic pitch class (`0 = C .. 11 = B`).
    pub sa_pc: u8,
    pub tanpura: TanpuraTuning,
    /// Static/nyasa cent offset from 12-TET for each degree `0..12` above `Sa`.
    static_cents: [f32; 12],
    /// Ascending (*Arohana*) cent offset for each degree `0..12` above `Sa`.
    asc_cents: [f32; 12],
    /// Descending (*Avarohana*) cent offset for each degree `0..12` above `Sa`.
    desc_cents: [f32; 12],
    /// Pure 5-limit ratios `r_0..r_11` for E8 sympathetic coupling.
    ratios: [f64; 12],
}

impl Default for ShrutiResolver {
    fn default() -> Self {
        Self::new(TuningSystem::TwelveTet, 0, TanpuraTuning::SaPa)
    }
}

impl ShrutiResolver {
    pub fn new(tuning: TuningSystem, sa_pc: u8, tanpura: TanpuraTuning) -> Self {
        let sa_pc = sa_pc % 12;
        let mut static_cents = [0.0_f32; 12];
        let mut asc_cents = [0.0_f32; 12];
        let mut desc_cents = [0.0_f32; 12];
        let mut ratios = [1.0_f64; 12];

        for deg in 0..12_u8 {
            if !tuning.is_pure() {
                ratios[deg as usize] = 2.0_f64.powf(f64::from(deg) / 12.0);
                continue;
            }
            let r_static = resolve_shruti_ratio(deg, MelodicDir::Static, None, 2.0, tanpura);
            let r_asc = if tuning == TuningSystem::Shruti22 {
                resolve_shruti_ratio(deg, MelodicDir::Asc, None, 0.5, tanpura)
            } else {
                r_static
            };
            let r_desc = if tuning == TuningSystem::Shruti22 {
                resolve_shruti_ratio(deg, MelodicDir::Desc, None, 0.5, tanpura)
            } else {
                r_static
            };
            let base = f64::from(deg) * 100.0;
            static_cents[deg as usize] = (1200.0 * r_static.log2() - base) as f32;
            asc_cents[deg as usize] = (1200.0 * r_asc.log2() - base) as f32;
            desc_cents[deg as usize] = (1200.0 * r_desc.log2() - base) as f32;
            ratios[deg as usize] = r_static;
        }

        Self {
            tuning,
            sa_pc,
            tanpura,
            static_cents,
            asc_cents,
            desc_cents,
            ratios,
        }
    }

    pub fn from_project(project: &Project) -> Self {
        let tuning = project
            .tuning
            .as_deref()
            .and_then(TuningSystem::from_slug)
            .unwrap_or(TuningSystem::TwelveTet);
        let sa_pc = parse_tonic_pc(&project.key);
        let ascent = project.ascent.unwrap_or(0.5);
        let level = project
            .raga
            .as_deref()
            .and_then(AscentLevel::from_slug)
            .unwrap_or_else(|| AscentLevel::from_unit(ascent));
        let tanpura = project
            .tanpura
            .as_ref()
            .and_then(|t| t.string.as_deref())
            .map(TanpuraTuning::from_slug)
            .unwrap_or_else(|| level.profile().tanpura);
        Self::new(tuning, sa_pc, tanpura)
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.tuning.is_pure()
    }

    /// Resolve cent offset for a MIDI pitch in zero allocations on the audio thread.
    #[inline]
    pub fn cents_for(&self, pitch: u8, dir: MelodicDir, follow: f32) -> f32 {
        if !self.is_active() || follow <= 0.0 {
            return 0.0;
        }
        let deg = ((i32::from(pitch) - i32::from(self.sa_pc)).rem_euclid(12)) as usize;
        let target = match dir {
            MelodicDir::Asc => self.asc_cents[deg],
            MelodicDir::Desc => self.desc_cents[deg],
            MelodicDir::Static => self.static_cents[deg],
        };
        target * follow.clamp(0.0, 1.0)
    }

    /// Active 12-degree pure ratios for E8 sympathetic resonance locking.
    #[inline]
    pub fn ratios(&self) -> &[f64; 12] {
        &self.ratios
    }
}

/// Context-aware 22-shruti ratio solver (drone lock + directional pull + Samvadi 3:2/4:3).
pub fn resolve_shruti_ratio(
    semitone: u8,
    dir: MelodicDir,
    neighbor_ratio: Option<f64>,
    dur_beats: f64,
    tanpura: TanpuraTuning,
) -> f64 {
    let deg = semitone % 12;
    let (low, high) = shruti_twins(deg);
    let r_lo = low.ratio();
    let r_hi = high.ratio();
    if (r_lo - r_hi).abs() < 1e-9 {
        return r_lo;
    }

    let is_komal = matches!(deg, 1 | 3 | 8 | 10);
    let score = |r: f64| -> f64 {
        let mut cost = 0.0;
        // 1. Directional Arohana / Avarohana pull (±21.51c syntonic comma).
        cost += match (dir, is_komal) {
            (MelodicDir::Asc, false) => {
                if (r - r_hi).abs() < 1e-6 {
                    0.0
                } else {
                    0.42
                }
            }
            (MelodicDir::Desc, true) => {
                if (r - r_lo).abs() < 1e-6 {
                    0.0
                } else {
                    0.42
                }
            }
            (MelodicDir::Static, _) => 0.0,
            _ => 0.10,
        };

        // 2. Drone harmonic lock (weighted by note sustain duration).
        let sustain_w = (dur_beats / 1.5).clamp(0.25, 1.8);
        cost += sustain_w * drone_dissonance_cost(deg, r, tanpura);

        // 3. Pairwise Samvadi 3:2 or 4:3 lock with melodic neighbor.
        if let Some(nr) = neighbor_ratio {
            let interval = if r >= nr { r / nr } else { nr / r };
            let err_p5 = (1200.0 * (interval / 1.5).log2()).abs();
            let err_p4 = (1200.0 * (interval / (4.0 / 3.0)).log2()).abs();
            let min_err = err_p5.min(err_p4);
            if min_err < 28.0 {
                cost += 0.065 * min_err;
            }
        }
        cost
    };

    if score(r_lo) <= score(r_hi) {
        r_lo
    } else {
        r_hi
    }
}

fn drone_dissonance_cost(deg: u8, ratio: f64, tanpura: TanpuraTuning) -> f64 {
    // Prefer exact low-complexity 5-limit consonances against the active tanpura strings.
    let anchor = match tanpura {
        TanpuraTuning::SaPa => 1.5,
        TanpuraTuning::SaMa => 4.0 / 3.0,
        TanpuraTuning::SaNi => 15.0 / 8.0,
    };
    let prefer_ratio = match (deg, tanpura) {
        (2, TanpuraTuning::SaPa) => 9.0 / 8.0,   // 3/2 * 3/2 / 2
        (2, TanpuraTuning::SaMa) => 10.0 / 9.0,  // 4/3 * 5/6
        (4, _) => 5.0 / 4.0,                     // pure 5th harmonic of Sa
        (5, _) => 4.0 / 3.0,                     // pure Ma
        (6, _) => 45.0 / 32.0,                   // 3/2 * 15/16 = pure tivra Ma
        (9, TanpuraTuning::SaMa) => 5.0 / 3.0,   // 4/3 * 5/4
        (9, TanpuraTuning::SaPa) => 27.0 / 16.0, // 3/2 * 9/8
        (10, TanpuraTuning::SaMa) => 16.0 / 9.0, // 4/3 * 4/3
        (10, _) => 9.0 / 5.0,
        (11, _) => 15.0 / 8.0, // 3/2 * 5/4
        (1, _) => 16.0 / 15.0,
        (3, _) => 6.0 / 5.0,
        (8, _) => 8.0 / 5.0,
        _ => anchor,
    };
    let cents_diff = (1200.0 * (ratio / prefer_ratio).log2()).abs();
    cents_diff * 0.02
}

/// Convert an exact shruti ratio and tonic MIDI pitch to `(midi, cents)`.
pub fn ratio_to_tuned_note(sa_midi: u8, octave_offset: i8, ratio: f64) -> (u8, f32) {
    let total_cents = 1200.0 * ratio.log2() + f64::from(octave_offset) * 1200.0;
    let semi_delta = (total_cents / 100.0).round() as i32;
    let pitch = (i32::from(sa_midi) + semi_delta).clamp(0, 127) as u8;
    let cents = (total_cents - f64::from(semi_delta) * 100.0) as f32;
    (pitch, cents)
}

/// Parse tonic pitch class (`0 = C .. 11 = B`) from any Nada key string (`"D dorian"`, `"F# minor"`, `"Bb"`, etc.).
pub fn parse_tonic_pc(key: &str) -> u8 {
    let trimmed = key.trim();
    let mut chars = trimmed.chars();
    let Some(letter) = chars.next() else {
        return 2; // D default
    };
    let base: i32 = match letter.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => 2,
    };
    let acc: i32 = match chars.next() {
        Some('#') | Some('♯') => 1,
        Some('b') | Some('♭') => -1,
        _ => 0,
    };
    (base + acc).rem_euclid(12) as u8
}

/// Convert tonic pitch class (`0..12`) to a resonant Tanpura Sa frequency around `D3..C4` (`130..247 Hz`).
pub fn tonic_pc_to_sa_hz(sa_pc: u8) -> f32 {
    let midi = 48.0 + f32::from(sa_pc % 12); // C3 (130.8 Hz) .. B3 (246.9 Hz)
    440.0 * 2.0_f32.powf((midi - 69.0) / 12.0)
}

/// 6 playable tuned pads for Klanklab / Start anchored on `Sa` using the active `AscentLevel`.
pub fn tuned_pads_for_level(sa_pc: u8, level: AscentLevel, pure: bool) -> [(u8, f32); 6] {
    let prof = level.profile();
    let sa_midi = 60 + (sa_pc % 12);
    let resolver = ShrutiResolver::new(
        if pure {
            TuningSystem::Shruti22
        } else {
            TuningSystem::TwelveTet
        },
        sa_pc,
        prof.tanpura,
    );
    let scale = prof.arohana_semis;
    std::array::from_fn(|i| {
        let (semi, oct) = if i < scale.len() {
            (scale[i], 0_u8)
        } else {
            (scale[i % scale.len()], 12_u8)
        };
        let pitch = (sa_midi + semi + oct).min(96);
        let cents = resolver.cents_for(pitch, MelodicDir::Static, 1.0);
        (pitch, cents)
    })
}

/// Exact 3-fold Tihai landing solver: computes `[t_0, t_1, t_2]` so the 3rd statement lands on `sam_beat`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TihaiPlan {
    pub start_beat: f64,
    pub palla_beats: f64,
    pub dam_beats: f64,
    pub landings: [f64; 3],
}

pub fn solve_tihai(sam_beat: f64, palla_beats: f64, dam_beats: f64) -> TihaiPlan {
    let palla = palla_beats.clamp(0.25, 8.0);
    let dam = dam_beats.clamp(0.0, 4.0);
    let stride = palla + dam;
    let total = 3.0 * palla + 2.0 * dam;
    let start = (sam_beat - total).max(0.0);
    let l0 = start + palla;
    let l1 = l0 + stride;
    let l2 = l1 + stride;
    TihaiPlan {
        start_beat: start,
        palla_beats: palla,
        dam_beats: dam,
        landings: [l0, l1, l2],
    }
}

/// Four macro phases of the sublimation arc (*Adem-reis* in plain Dutch UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SadhanaPhase {
    UitStilte = 0,
    EerstePols = 1,
    VolleStroom = 2,
    TerugNaarRust = 3,
}

impl SadhanaPhase {
    pub const ALL: [Self; 4] = [
        Self::UitStilte,
        Self::EerstePols,
        Self::VolleStroom,
        Self::TerugNaarRust,
    ];

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::UitStilte => "1. Uit stilte",
            Self::EerstePols => "2. Eerste pols",
            Self::VolleStroom => "3. Volle stroom",
            Self::TerugNaarRust => "4. Terug naar rust",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::UitStilte => "Vrije opening met alleen grondtoon en ademruimte.",
            Self::EerstePols => "Rustige hartslag ontstaat zonder harde drums.",
            Self::VolleStroom => "Alle lagen vloeien samen richting het omslagpunt.",
            Self::TerugNaarRust => "Lagen verstillen stap voor stap terug in open ruimte.",
        }
    }
}

/// Apply a deterministic 4-phase sublimation arc across a whole `Project`.
///
/// Sets pure 22-shruti tuning, configures the living Tanpura ground tone, builds
/// 4 macro sections (`Uit stilte` -> `Eerste pols` -> `Volle stroom` -> `Terug naar rust`),
/// and writes a smooth `tide` sublimation curve with a sharp *Drempel* (`snap = true`)
/// landing into quiet resolution.
pub fn apply_sadhana_arc(project: &mut Project, start_ascent: f64, peak_ascent: f64) -> String {
    let start = start_ascent.clamp(0.0, 1.0);
    let peak = peak_ascent.clamp(0.0, 1.0);
    let level = AscentLevel::from_unit(peak);
    let prof = level.profile();

    project.tuning = Some(TuningSystem::Shruti22.slug().to_string());
    project.raga = Some(level.raga_slug().to_string());
    project.ascent = Some(peak);
    project.light = prof.preferred_light;
    project.tanpura = Some(crate::project::TanpuraConfig {
        enabled: true,
        string: Some(prof.tanpura.slug().to_string()),
        jawari: Some(f64::from(prof.jawari_openness)),
        level_db: Some(-16.0),
    });

    let end_beat = arrangement_beats(project, 64.0);
    let q1 = (end_beat * 0.25).round().max(8.0);
    let q2 = (end_beat * 0.50).round().max(q1 + 8.0);
    let q3 = (end_beat * 0.78).round().max(q2 + 8.0);
    let phases = [
        ("Uit_stilte", 0.0, q1),
        ("Eerste_pols", q1, q2),
        ("Volle_stroom", q2, q3),
        ("Terug_naar_rust", q3, end_beat),
    ];
    project.sections = phases
        .into_iter()
        .map(|(name, start, end)| {
            (
                name.into(),
                Section {
                    start_beats: start,
                    length_beats: end - start,
                    key: None,
                },
            )
        })
        .collect();

    // Macro sublimation Tide curve with a clean Drempel snap at the start of phase 4.
    project.tide = vec![
        TidePoint {
            beat: 0.0,
            value: (0.12 + 0.12 * start).clamp(0.05, 0.95),
            snap: false,
        },
        TidePoint {
            beat: q1,
            value: (0.28 + 0.20 * start).clamp(0.10, 0.95),
            snap: false,
        },
        TidePoint {
            beat: q2,
            value: (0.48 + 0.34 * peak).clamp(0.20, 0.95),
            snap: false,
        },
        TidePoint {
            beat: (q3 - 0.5).max(q2 + 1.0),
            value: (0.62 + 0.30 * peak).clamp(0.25, 0.96),
            snap: false,
        },
        TidePoint {
            beat: q3,
            value: 0.10,
            snap: true,
        },
        TidePoint {
            beat: end_beat,
            value: 0.06,
            snap: false,
        },
    ];

    add_tanpura_track_for_span(project, end_beat);

    format!(
        "Adem-reis in vier fasen opgebouwd met Reine klank ({})",
        level.label_nl()
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowcaseKind {
    AdemReis,
    Discipline,
    Avondtrio,
    Nachtbrons,
    MondInDeZak,
}

impl ShowcaseKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::AdemReis => "Adem-reis",
            Self::Discipline => "Discipline",
            Self::Avondtrio => "Avondtrio",
            Self::Nachtbrons => "Nachtbrons",
            Self::MondInDeZak => "Mond in de Zak",
        }
    }
}

/// Build a complete, editable showcase using only built-in instruments and effects.
pub fn build_showcase_project(kind: ShowcaseKind) -> Result<Project, String> {
    let (key, tempo_bpm) = match kind {
        ShowcaseKind::AdemReis => ("D minor", 92.0),
        ShowcaseKind::Discipline => ("E minor", 112.0),
        ShowcaseKind::Avondtrio => ("D dorian", 94.0),
        ShowcaseKind::Nachtbrons => ("F minor", 142.0),
        ShowcaseKind::MondInDeZak => ("F minor", 100.0),
    };
    let mut project = Project {
        key: key.into(),
        tempo_bpm,
        ..Project::default()
    };
    match kind {
        ShowcaseKind::Nachtbrons => hiphop::nachtbrons(&mut project)?,
        ShowcaseKind::MondInDeZak => hiphop::mond_in_de_zak(&mut project)?,
        ShowcaseKind::AdemReis => {
            let flute = device(
                "bansuri",
                &[
                    ("breath", 0.35),
                    ("meend_ms", 150.0),
                    ("vibrato_depth", 0.22),
                ],
                &[],
            );
            let choir = Device {
                corners: [
                    "mycelium_strings",
                    "ferrofluid_choir",
                    "quantum_cello",
                    "bowed_glass",
                ]
                .map(str::to_owned)
                .into(),
                ..device(
                    "chimera",
                    &[
                        ("morph_x", 0.14),
                        ("morph_y", 0.20),
                        ("attack_ms", 420.0),
                        ("release_ms", 950.0),
                    ],
                    &[],
                )
            };
            // A late breath answers the drone, the choir rises at beat 16 and drops at the threshold.
            showcase_part(
                &mut project,
                "bamboefluit",
                flute,
                -9.0,
                -0.13,
                &[
                    (
                        8.0,
                        8.0,
                        "0 D4 2.6 .62\n3 F4 1.2 .52\n4.25 G4 1.65 .57\n6 D4 1.7 .51",
                    ),
                    (
                        16.0,
                        16.0,
                        "0 F4 2.8 .66\n3 G4 1.5 .61\n5 A4 2.6 .74\n9 C5 1.3 .68\n10.25 A4 2.5 .63\n13 G4 1 .55\n14 F4 1.6 .50",
                    ),
                    (
                        32.0,
                        18.0,
                        "0 A4 3.4 .77\n3.25 C5 1.6 .72\n4.75 D5 3.0 .79\n8.5 C5 1.8 .72\n10.25 A4 2.5 .65\n13.5 G4 1.4 .61\n15 F4 1.25 .54\n16.5 D4 1.3 .48",
                    ),
                    (51.0, 5.0, "0 A3 1.35 .48\n1.25 D4 3.15 .47"),
                ],
            );
            showcase_part(
                &mut project,
                "klankkoor",
                choir,
                -15.0,
                0.17,
                &[
                    (
                        16.0,
                        16.0,
                        "0 D3 7.5 .56\n0 A3 7.2 .47\n8 C3 7.5 .52\n8 G3 7.2 .46",
                    ),
                    (
                        32.0,
                        18.0,
                        "0 D3 7.5 .65\n0 F3 7.4 .52\n0 A3 7.6 .58\n8 C3 4.8 .56\n8 G3 4.8 .53\n13 D3 4.9 .58\n13 A3 4.8 .51",
                    ),
                ],
            );
            apply_sadhana_arc(&mut project, 0.08, AscentLevel::KrachtEnVuur.unit());
            apply_kamerband(&mut project, RoomFeel::OpenKapel, 0.68)?;
        }
        ShowcaseKind::Discipline => {
            blend_songkits(
                &mut project,
                &[(
                    SongKitId::KingCrimsonDiscipline,
                    InfluenceLayers {
                        key_tempo: false,
                        ..InfluenceLayers::ALL
                    },
                )],
                false,
            );
        }
        ShowcaseKind::Avondtrio => {
            let flute = device(
                "bansuri",
                &[("breath", 0.41), ("warmth", 0.72), ("meend_ms", 85.0)],
                &[],
            );
            let choir = Device {
                corners: [
                    "ferrofluid_choir",
                    "mycelium_strings",
                    "lovers_pad",
                    "quantum_cello",
                ]
                .map(str::to_owned)
                .into(),
                ..device(
                    "chimera",
                    &[("morph_x", 0.24), ("morph_y", 0.20), ("attack_ms", 290.0)],
                    &[],
                )
            };
            let bass = device(
                "guitar",
                &[("pick_pos", 0.31), ("damping", 0.63), ("cutoff_hz", 2200.0)],
                &[("style", "warm_bass")],
            );
            // A D pedal ties the minor ninth to a G6 voicing. The flute brings out Dorian's B natural.
            showcase_part(
                &mut project,
                "bamboefluit",
                flute,
                -8.0,
                -0.18,
                &[(
                    0.0,
                    8.0,
                    "0 D4 1.55 .68\n1.5 F4 .9 .60\n2.5 A4 1.1 .72\n4 B4 1.05 .68\n5.25 A4 .6 .56\n6 E4 .7 .54\n6.75 D4 .95 .64",
                )],
            );
            showcase_part(
                &mut project,
                "koor",
                choir,
                -16.0,
                0.20,
                &[(
                    0.0,
                    8.0,
                    "0 F3 3.8 .58\n0 A3 3.8 .49\n0 E4 3.6 .42\n4 G3 3.7 .57\n4 B3 3.7 .47\n4 E4 3.6 .42",
                )],
            );
            showcase_part(
                &mut project,
                "warme_bas",
                bass,
                -10.0,
                0.0,
                &[(
                    0.0,
                    8.0,
                    "0 D2 2.15 .76\n2.75 A2 .55 .59\n3.5 C3 .35 .52\n4 D2 1.65 .75\n6 G2 .85 .64\n7.25 A2 .4 .59",
                )],
            );
            arrange_project(&mut project, VormBoog::RustigeReis)?;
            apply_kamerband(&mut project, RoomFeel::HoutenKamer, 0.72)?;
        }
    }
    project.validate()?;
    Ok(project)
}

fn showcase_part(
    project: &mut Project,
    name: &str,
    instrument: Device,
    gain_db: f64,
    pan: f64,
    phrases: &[(f64, f64, &str)],
) {
    let clips = phrases
        .iter()
        .map(|&(start_beats, length_beats, notes)| {
            Clip::Notes(NoteClip {
                start_beats,
                length_beats,
                notes: notes.into(),
                loop_beats: None,
            })
        })
        .collect();
    project.order.push(name.into());
    project.tracks.insert(
        name.into(),
        Track {
            instrument: Some(instrument),
            gain_db,
            pan,
            clips,
            ..Track::default()
        },
    );
}

fn arrangement_beats(project: &Project, minimum: f64) -> f64 {
    project
        .tracks
        .values()
        .flat_map(|track| &track.clips)
        .map(clip_end)
        .fold(minimum, f64::max)
}

fn clip_end(clip: &Clip) -> f64 {
    match clip {
        Clip::Notes(note) => note.start_beats + note.length_beats,
        Clip::Audio(audio) => audio.start_beats + audio.length_beats,
    }
}

/// Materialize the configured ground tone as an arrangement track if needed.
pub fn add_tanpura_track(project: &mut Project) -> String {
    add_tanpura_track_for_span(project, arrangement_beats(project, 4.0))
}

fn add_tanpura_track_for_span(project: &mut Project, end_beat: f64) -> String {
    let pitch = 48 + parse_tonic_pc(&project.key);
    let note_clip = |start_beats: f64| {
        let length_beats = end_beat - start_beats;
        Clip::Notes(NoteClip {
            start_beats,
            length_beats,
            notes: format!("0 {pitch} {length_beats} 0.72"),
            ..NoteClip::default()
        })
    };
    if let Some(name) = project.order.iter().find(|name| {
        project.tracks[*name]
            .instrument
            .as_ref()
            .is_some_and(|device| device.kind == "tanpura")
    }) {
        let track = project.tracks.get_mut(name).expect("ordered track");
        let available = track.clips.iter().map(clip_end).fold(0.0, f64::max);
        if crate::engine::frame_at(end_beat, project.tempo_bpm)
            > crate::engine::frame_at(available, project.tempo_bpm)
        {
            track.clips.push(note_clip(available));
        }
        return name.clone();
    }
    let name = std::iter::once("grondtoon".to_owned())
        .chain((2..).map(|i| format!("grondtoon_{i}")))
        .find(|name| !project.tracks.contains_key(name))
        .expect("free ground-tone track name");
    let config = project.tanpura.as_ref();
    let shruti = ShrutiResolver::from_project(project);
    let device = Device {
        kind: "tanpura".into(),
        params: [
            (
                "tuning".into(),
                Setting::Choice(shruti.tanpura.slug().into()),
            ),
            (
                "jawari".into(),
                Setting::Number(config.and_then(|c| c.jawari).unwrap_or(0.62)),
            ),
            ("breath".into(), Setting::Number(0.45)),
            ("autonomous".into(), Setting::Switch(false)),
        ]
        .into(),
        ..Device::default()
    };
    project.tracks.insert(
        name.clone(),
        Track {
            instrument: Some(device),
            clips: vec![note_clip(0.0)],
            gain_db: config.and_then(|c| c.level_db).unwrap_or(-16.0),
            depth: Some(0.72),
            shruti_follow: Some(0.0),
            ..Track::default()
        },
    );
    project.order.push(name.clone());
    name
}

/// Render a seamless crossfaded stereo Tanpura loop for live `Grondtoon` / `Voel de grondtoon` audition.
pub fn render_tanpura_loop(
    sa_hz: f32,
    tuning: TanpuraTuning,
    jawari: f32,
    seconds: f32,
) -> Vec<Frame> {
    let sr = crate::SAMPLE_RATE as usize;
    let dur_s = seconds.clamp(3.0, 12.0);
    let len = (dur_s * sr as f32).round() as usize;
    let xfade = (0.85 * sr as f32).round() as usize;
    let warmup = (2.2 * sr as f32).round() as usize;

    let mut engine = AdharaShadjaEngine::new();
    engine.set_sa_hz(sa_hz);
    let params = TanpuraParams {
        tuning,
        jawari: jawari.clamp(0.15, 0.95),
        cycle_s: dur_s.clamp(4.4, 7.2),
        breath: 0.35,
        autonomous: true,
        ..TanpuraParams::default()
    };

    for _ in 0..warmup {
        let _ = engine.sample(&params);
    }
    let mut raw = Vec::with_capacity(len + xfade);
    for _ in 0..(len + xfade) {
        raw.push(engine.sample(&params));
    }

    // Equal-power tail-into-head crossfade for click-free infinite looping.
    let mut out = raw[..len].to_vec();
    for i in 0..xfade.min(len) {
        let t = i as f32 / xfade.max(1) as f32;
        let fade_in = (t * std::f32::consts::FRAC_PI_2).sin();
        let fade_out = (t * std::f32::consts::FRAC_PI_2).cos();
        let head = out[i];
        let tail = raw[len + i];
        out[i] = [
            head[0] * fade_in + tail[0] * fade_out,
            head[1] * fade_in + tail[1] * fade_out,
        ];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showcases_are_asset_free_and_keep_their_musical_forms() {
        use crate::room_band::KAMERBAND_RETURN;

        let adem = build_showcase_project(ShowcaseKind::AdemReis).unwrap();
        let discipline = build_showcase_project(ShowcaseKind::Discipline).unwrap();
        let trio = build_showcase_project(ShowcaseKind::Avondtrio).unwrap();
        for (project, key, tempo) in [
            (&adem, "D minor", 92.0),
            (&discipline, "E minor", 112.0),
            (&trio, "D dorian", 94.0),
        ] {
            assert_eq!(project.key, key);
            assert_eq!(project.tempo_bpm, tempo);
            assert!(project.sounds.is_empty());
            let text = project.to_text().unwrap();
            assert_eq!(Project::parse(&text).unwrap(), *project);
        }

        assert_eq!(adem.tuning.as_deref(), Some("22_shruti"));
        assert_eq!(adem.order, ["bamboefluit", "klankkoor", "grondtoon"]);
        assert_eq!(
            adem.tracks["klankkoor"]
                .instrument
                .as_ref()
                .unwrap()
                .corners[0],
            "mycelium_strings"
        );
        assert!(adem.tanpura.unwrap().enabled);
        assert_eq!(adem.sections.len(), 4);
        let threshold = adem.sections["Terug_naar_rust"].start_beats;
        assert!(
            adem.tide
                .iter()
                .any(|point| point.snap && point.beat == threshold)
        );
        assert_eq!(
            adem.returns[KAMERBAND_RETURN].fx[0].params["decay_s"],
            Setting::Number(3.4)
        );

        for (name, kind, period) in [
            ("crimson_six", "guitar", Some(1.5)),
            ("crimson_seven", "guitar", Some(1.75)),
            ("crimson_stick_voicing_bass", "guitar", Some(5.25)),
            ("crimson_kala_wood", "kala", Some(3.5)),
            ("crimson_dry_kit", "kit", Some(4.0)),
            ("crimson_mellotron_vocal", "chimera", None),
        ] {
            let track = &discipline.tracks[name];
            assert_eq!(track.instrument.as_ref().unwrap().kind, kind);
            let Clip::Notes(clip) = &track.clips[0] else {
                panic!("{name} must have notes")
            };
            assert_eq!(clip.loop_beats, period);
        }

        assert_eq!(trio.order, ["bamboefluit", "koor", "warme_bas"]);
        assert_eq!(trio.sections.len(), 5);
        assert!(trio.sections.contains_key("adem_drempel"));
        assert_eq!(
            trio.returns[KAMERBAND_RETURN].fx[0].params["decay_s"],
            Setting::Number(1.35)
        );
        assert!(
            !trio.tracks["warme_bas"]
                .sends
                .contains_key(KAMERBAND_RETURN)
        );
    }

    #[test]
    fn renderer_sounds_the_pure_third_and_keeps_default_frequency_bit_exact() {
        use crate::{Engine, SAMPLE_RATE};
        use std::path::Path;

        let mut project = Project::parse(
            r#"
key = "C"
order = ["tone"]
[tracks.tone.instrument]
kind = "synth"
params = { wave_a = "sine", wave_b = "sine", osc_mix = 0, attack_ms = 0 }
[[tracks.tone.clips]]
kind = "notes"
start_beats = 0
length_beats = 2
notes = "0 E5 2 0.7"
"#,
        )
        .unwrap();
        let render = |project: &Project| {
            let mut engine = Engine::prepare(project, Path::new("."), None).unwrap();
            let mut frames = vec![[0.0; 2]; (SAMPLE_RATE / 2) as usize];
            engine.render(&mut frames);
            frames
        };
        let legacy = render(&project);
        project.tuning = Some("12tet".into());
        let equal = render(&project);
        assert!(
            legacy
                .iter()
                .zip(&equal)
                .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits))
        );
        project.tuning = Some("22_shruti".into());
        let pure = render(&project);
        let frequency = |frames: &[Frame]| {
            let crossings: Vec<_> = frames
                .windows(2)
                .enumerate()
                .skip(1024)
                .filter_map(|(i, pair)| {
                    let [a, b] = [f64::from(pair[0][0]), f64::from(pair[1][0])];
                    (a < 0.0 && b >= 0.0).then(|| i as f64 - a / (b - a))
                })
                .collect();
            f64::from(SAMPLE_RATE) * (crossings.len() - 1) as f64
                / (crossings.last().unwrap() - crossings[0])
        };
        let c5 = 440.0 * 2.0_f64.powf(3.0 / 12.0);
        assert!((frequency(&legacy) - c5 * 2.0_f64.powf(4.0 / 12.0)).abs() < 0.1);
        assert!((frequency(&pure) - c5 * 5.0 / 4.0).abs() < 0.1);
        project.tracks.get_mut("tone").unwrap().shruti_follow = Some(0.0);
        assert_eq!(render(&project), legacy);
    }

    #[test]
    fn sadhana_round_trips_and_renders_an_audible_ground() {
        use crate::Engine;
        use std::path::Path;

        let mut project = Project::default();
        apply_sadhana_arc(&mut project, 0.12, 0.76);
        let text = project.to_text().unwrap();
        let project = Project::parse(&text).unwrap();
        assert_eq!(project.to_text().unwrap(), text);
        assert_eq!(project.sections.len(), 4);
        assert_eq!(project.sections["Terug_naar_rust"].start_beats, 50.0);
        assert_eq!(project.tide.iter().filter(|point| point.snap).count(), 1);
        let mut engine = Engine::prepare(&project, Path::new("."), None).unwrap();
        let mut frames = [[0.0; 2]; 8192];
        engine.render(&mut frames);
        assert!(frames.iter().flatten().all(|sample| sample.is_finite()));
        assert!(frames.iter().flatten().any(|sample| sample.abs() > 0.005));
    }

    #[test]
    fn shruti_table_has_22_monotonic_exact_5_limit_ratios() {
        assert_eq!(SHRUTIS_22.len(), 22);
        assert!((SHRUTIS_22[0].cents() - 0.0).abs() < 1e-9);
        assert!((SHRUTIS_22[13].cents() - 701.955_000_865).abs() < 1e-6); // Pa = 3/2
        assert!((SHRUTIS_22[7].cents() - 386.313_713_865).abs() < 1e-6); // G1 = 5/4
        for w in SHRUTIS_22.windows(2) {
            assert!(w[1].cents() > w[0].cents(), "shrutis must ascend strictly");
        }
        // Syntonic comma between r1 (256/243) and r2 (16/15).
        let comma = SHRUTIS_22[2].cents() - SHRUTIS_22[1].cents();
        assert!((comma - SYNTONIC_COMMA_CENTS).abs() < 1e-4);
    }

    #[test]
    fn shruti_resolver_handles_directional_comma_and_drone_lock() {
        // Ascending tivra Ma leans up toward Pa (729/512 vs 45/32).
        let asc_m = resolve_shruti_ratio(6, MelodicDir::Asc, None, 0.25, TanpuraTuning::SaPa);
        let static_m = resolve_shruti_ratio(6, MelodicDir::Static, None, 2.0, TanpuraTuning::SaPa);
        assert!(asc_m > static_m);

        // Descending komal Ga leans down (32/27 vs 6/5).
        let desc_g = resolve_shruti_ratio(3, MelodicDir::Desc, None, 0.25, TanpuraTuning::SaPa);
        assert!((desc_g - 32.0 / 27.0).abs() < 1e-9);

        // Sa-Pa prefers D2 (27/16); Sa-Ma prefers D1 (5/3).
        let d_pa = resolve_shruti_ratio(9, MelodicDir::Static, None, 2.0, TanpuraTuning::SaPa);
        let d_ma = resolve_shruti_ratio(9, MelodicDir::Static, None, 2.0, TanpuraTuning::SaMa);
        assert!((d_pa - 27.0 / 16.0).abs() < 1e-9);
        assert!((d_ma - 5.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn ascent_levels_have_plain_dutch_labels_with_zero_em_dashes() {
        for level in AscentLevel::ALL {
            assert!(!level.label_nl().contains('\u{2014}'));
            assert!(!level.subtitle_nl().contains('\u{2014}'));
            assert_eq!(AscentLevel::from_slug(level.raga_slug()), Some(level));
        }
        for phase in SadhanaPhase::ALL {
            assert!(!phase.label_nl().contains('\u{2014}'));
            assert!(!phase.help_nl().contains('\u{2014}'));
        }
    }

    #[test]
    fn tihai_solver_lands_exact_third_stroke_on_sam() {
        let plan = solve_tihai(16.0, 2.5, 0.5);
        assert!((plan.landings[2] - 16.0).abs() < 1e-9);
        assert!((plan.landings[1] - 13.0).abs() < 1e-9);
        assert!((plan.landings[0] - 10.0).abs() < 1e-9);
        assert!((plan.start_beat - 7.5).abs() < 1e-9);
    }

    #[test]
    fn tanpura_loop_is_finite_and_seamless() {
        let frames = render_tanpura_loop(146.832, TanpuraTuning::SaPa, 0.65, 3.5);
        assert!(!frames.is_empty());
        let peak = frames
            .iter()
            .fold(0.0_f32, |m, &[l, r]| m.max(l.abs()).max(r.abs()));
        assert!(peak > 0.03 && peak <= 1.0);
        assert!(frames.iter().all(|&[l, r]| l.is_finite() && r.is_finite()));
    }
}
