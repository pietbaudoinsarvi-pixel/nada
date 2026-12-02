//! Chimera: a four-corner timbre hybridizer in the spirit of NSynth Super and DDSP.
//!
//! A sound is reduced to a [`TimbreDna`]: 48 harmonic amplitudes and 16 noise bands at 32
//! moments of a note, plus the spectrum of its attack. [`ChimeraEngine`] holds four of them on
//! the corners of an XY pad and plays the timbre in between. It interpolates the harmonic
//! spectrum itself, so the hybrid is one new instrument and not four sounds faded together.
//!
//! Everything a note needs is allocated when the engine is built. `render_frame`, `note_on`
//! and `note_off` never touch the heap.

use super::Svf;
use crate::Frame;
use crate::dsp::{Ramp, TRANSITION, fade};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, TAU};
use std::sync::Arc;

pub const HARMONICS: usize = 48;
pub const NOISE_BANDS: usize = 16;
pub const DNA_FRAMES: usize = 32;
/// Length of the trajectory a [`TimbreDna`] describes. A held note stays on the last frame.
pub const DNA_SECONDS: f32 = 2.5;
pub const VOICES: usize = 16;

const RATE: f32 = crate::SAMPLE_RATE as f32;
/// Spectra, envelopes and partial frequencies move once per this many samples.
const CONTROL: u32 = 32;
const TICK_S: f32 = CONTROL as f32 / RATE;
/// Built-in archetypes place their formants as if played at this pitch (A3).
const REFERENCE_HZ: f32 = 220.0;
const FALLBACK_HZ: f32 = 220.0;
const MIN_ROOT_HZ: f32 = 55.0;
const MAX_ROOT_HZ: f32 = 1760.0;
const VOICE_GAIN: f32 = 0.25;
/// Harmonics quieter than this share of a frame count as absent.
const FLOOR: f32 = 1e-5;
/// Ear-weighted level every DNA is allowed at most, so bright sounds do not shout.
const LOUDNESS: f32 = 0.6;
const NOISE_LOW_HZ: f32 = 55.0;
const NOISE_HIGH_HZ: f32 = 17_000.0;
const NOISE_Q: f64 = 2.6;
const ANALYSIS_FFT: usize = 8192;
const BURST_SECONDS: f32 = 0.035;
/// Follow rate of the knobs that would otherwise step audibly (about 8 ms).
const SMOOTH: f32 = 0.08;
/// Largest share a partial drifts from its place at full `mutate` (about 35 cents).
const DETUNE: f32 = 0.02;
const MUTATE_FOLLOW: f32 = 0.0055;
const LANE: usize = 8;

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn bounded(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn clean(value: f32) -> f32 {
    bounded(value, 0.0, 1.0, 0.0)
}

/// Center of one of the 16 logarithmically spaced noise bands.
pub fn noise_band_hz(band: usize) -> f32 {
    let step = band.min(NOISE_BANDS - 1) as f32 / (NOISE_BANDS - 1) as f32;
    NOISE_LOW_HZ * (NOISE_HIGH_HZ / NOISE_LOW_HZ).powf(step)
}

fn noise_band_of(hz: f32) -> usize {
    let step = (hz / NOISE_LOW_HZ).ln() / (NOISE_HIGH_HZ / NOISE_LOW_HZ).ln();
    (step * (NOISE_BANDS - 1) as f32)
        .round()
        .clamp(0.0, (NOISE_BANDS - 1) as f32) as usize
}

/// How loud the ear takes energy at `hz` (A curve as a power weight, 1.0 at 1 kHz).
fn ear(hz: f32) -> f32 {
    let f2 = hz * hz;
    let a = 1.2589 * 12194.0 * 12194.0 * f2 * f2
        / ((f2 + 20.6 * 20.6)
            * ((f2 + 107.7 * 107.7) * (f2 + 737.9 * 737.9)).sqrt()
            * (f2 + 12194.0 * 12194.0));
    a * a
}

/// Chimera’s built-in sounds include procedural bodies and DNA distilled from studio recordings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Archetype {
    BowedGlass,
    ThroatChoir,
    BronzeReed,
    SubOrgan,
    PluckedMembrane,
    VaporBrass,
    IceMarimba,
    ElectricBow,
    MidwestGuitar,
    BansuriFlute,
    LoversPad,
    ImagineSaw,
    SadnessPiano,
    BreathVoice,
    ShamisenPluck,
    WoodContact,
    LiquidMercury,
    ShatteredObsidian,
    BioluminescentCoral,
    FerrofluidChoir,
    SolarBrassHarp,
    CryoBell,
    MyceliumStrings,
    QuantumCello,
}

pub(crate) const ARCHETYPE_PREFIX: &str = "archetype:";

impl Archetype {
    pub const ALL: [Archetype; 24] = [
        Archetype::BowedGlass,
        Archetype::ThroatChoir,
        Archetype::BronzeReed,
        Archetype::SubOrgan,
        Archetype::PluckedMembrane,
        Archetype::VaporBrass,
        Archetype::IceMarimba,
        Archetype::ElectricBow,
        Archetype::MidwestGuitar,
        Archetype::BansuriFlute,
        Archetype::LoversPad,
        Archetype::ImagineSaw,
        Archetype::SadnessPiano,
        Archetype::BreathVoice,
        Archetype::ShamisenPluck,
        Archetype::WoodContact,
        Archetype::LiquidMercury,
        Archetype::ShatteredObsidian,
        Archetype::BioluminescentCoral,
        Archetype::FerrofluidChoir,
        Archetype::SolarBrassHarp,
        Archetype::CryoBell,
        Archetype::MyceliumStrings,
        Archetype::QuantumCello,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Archetype::BowedGlass => "Bowed Glass",
            Archetype::ThroatChoir => "Throat Choir",
            Archetype::BronzeReed => "Bronze Reed",
            Archetype::SubOrgan => "Sub Organ",
            Archetype::PluckedMembrane => "Plucked Membrane",
            Archetype::VaporBrass => "Vapor Brass",
            Archetype::IceMarimba => "Ice Marimba",
            Archetype::ElectricBow => "Electric Bow",
            Archetype::MidwestGuitar => "Midwest Guitar",
            Archetype::BansuriFlute => "Bansuri Flute",
            Archetype::LoversPad => "Lovers Pad",
            Archetype::ImagineSaw => "Imagine Saw",
            Archetype::SadnessPiano => "Sadness Piano",
            Archetype::BreathVoice => "Breath Voice",
            Archetype::ShamisenPluck => "Shamisen Pluck",
            Archetype::WoodContact => "Wood Contact",
            Archetype::LiquidMercury => "Liquid Mercury",
            Archetype::ShatteredObsidian => "Shattered Obsidian",
            Archetype::BioluminescentCoral => "Bioluminescent Coral",
            Archetype::FerrofluidChoir => "Ferrofluid Choir",
            Archetype::SolarBrassHarp => "Solar Brass Harp",
            Archetype::CryoBell => "Cryo Bell",
            Archetype::MyceliumStrings => "Mycelium Strings",
            Archetype::QuantumCello => "Quantum Cello",
        }
    }

    /// The name `project.toml` uses, e.g. `bowed_glass`.
    pub fn key(self) -> &'static str {
        match self {
            Archetype::BowedGlass => "bowed_glass",
            Archetype::ThroatChoir => "throat_choir",
            Archetype::BronzeReed => "bronze_reed",
            Archetype::SubOrgan => "sub_organ",
            Archetype::PluckedMembrane => "plucked_membrane",
            Archetype::VaporBrass => "vapor_brass",
            Archetype::IceMarimba => "ice_marimba",
            Archetype::ElectricBow => "electric_bow",
            Archetype::MidwestGuitar => "midwest_guitar",
            Archetype::BansuriFlute => "bansuri_flute",
            Archetype::LoversPad => "lovers_pad",
            Archetype::ImagineSaw => "imagine_saw",
            Archetype::SadnessPiano => "sadness_piano",
            Archetype::BreathVoice => "breath_voice",
            Archetype::ShamisenPluck => "shamisen_pluck",
            Archetype::WoodContact => "wood_contact",
            Archetype::LiquidMercury => "liquid_mercury",
            Archetype::ShatteredObsidian => "shattered_obsidian",
            Archetype::BioluminescentCoral => "bioluminescent_coral",
            Archetype::FerrofluidChoir => "ferrofluid_choir",
            Archetype::SolarBrassHarp => "solar_brass_harp",
            Archetype::CryoBell => "cryo_bell",
            Archetype::MyceliumStrings => "mycelium_strings",
            Archetype::QuantumCello => "quantum_cello",
        }
    }

    pub fn subtitle_nl(self) -> &'static str {
        match self {
            Self::BowedGlass => "Strijk langs glas en hoor hoge glinsters om de toon deinen.",
            Self::ThroatChoir => "Een keeltoon zwelt aan tot een rond koor met een rafel van adem.",
            Self::BronzeReed => "Een bronzen tong bijt kort en zoemt helder door.",
            Self::SubOrgan => "De hoge pijpen spreken eerst en daaronder groeit een diepe bastoon.",
            Self::PluckedMembrane => {
                "Een getokkeld vel ploft zacht en laat een korte, holle toon los."
            }
            Self::VaporBrass => "Een zachte hoorn zwelt open tot het koper gaat glanzen.",
            Self::IceMarimba => {
                "Een tik op ijs laat een lage toon en twee hoge splinters naklinken."
            }
            Self::ElectricBow => {
                "Een elektrische snaar zwelt aan tot ze hoog boven de grondtoon zingt."
            }
            Self::MidwestGuitar => {
                "Een helder plectrum tikt tegen een snaar die ijl blijft rinkelen."
            }
            Self::BansuriFlute => {
                "Een ronde bamboetoon draagt een helder octaaf en een rand van adem."
            }
            Self::LoversPad => {
                "Een donkere synthtoon zwelt zacht en blijft warm onder je vingers hangen."
            }
            Self::ImagineSaw => {
                "Een heldere zaagtand snijdt door met een rand van zoemende boventonen."
            }
            Self::SadnessPiano => "Een zachte hamerslag laat een pianotoon langzaam uitdunnen.",
            Self::BreathVoice => "Een ruisende adem opent zich tot een zachte stemtoon.",
            Self::ShamisenPluck => {
                "Een droge tik opent een scherpe snaartoon met een zoemende rand."
            }
            Self::WoodContact => "Een droge tik op hout laat een korrelige trilling achter.",
            Self::LiquidMercury => {
                "Een zilveren druppel spat uiteen en vloeit samen tot één diepe bastoon."
            }
            Self::ShatteredObsidian => {
                "Zwart glas knapt onder je vinger en zingt verder langs de breuk."
            }
            Self::BioluminescentCoral => {
                "Een rif ademt van diep naar helder terwijl belletjes tussen de tonen opstijgen."
            }
            Self::FerrofluidChoir => {
                "Een donker koor trekt van ie naar aa, met een zilveren sis langs de klinker."
            }
            Self::SolarBrassHarp => {
                "Je tokkelt één gouden snaar en even later zingt de hele schaal mee."
            }
            Self::CryoBell => "Vijf ijle tonen lichten op in het ijs en doven van hoog naar laag.",
            Self::MyceliumStrings => {
                "Eén droge snaar trilt en diep onder de grond antwoorden er steeds meer."
            }
            Self::QuantumCello => {
                "De strijkstok bijt in het hout en boven de toon wiegt een kwint van kristal."
            }
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.strip_prefix(ARCHETYPE_PREFIX).unwrap_or(key);
        Self::ALL.into_iter().find(|a| a.key() == key)
    }

    /// The shared, analysed DNA of this archetype, built once per process.
    pub fn dna(self) -> Arc<TimbreDna> {
        static DNA: [std::sync::OnceLock<Arc<TimbreDna>>; Archetype::ALL.len()] =
            [const { std::sync::OnceLock::new() }; Archetype::ALL.len()];
        DNA[self as usize]
            .get_or_init(|| Arc::new(TimbreDna::archetype(self)))
            .clone()
    }
}

/// Corners A to D when a project names none.
pub const DEFAULT_CORNERS: [Archetype; 4] = [
    Archetype::BowedGlass,
    Archetype::ThroatChoir,
    Archetype::PluckedMembrane,
    Archetype::VaporBrass,
];

/// The timbre of one sound, small and fixed in size so two of them can be interpolated.
///
/// Amplitudes are those of a sine: a harmonic at 1.0 is a full-scale partial, and a noise
/// band at 1.0 carries the power of one such partial. Frame `i` lies at
/// [`TimbreDna::frame_seconds`] after the note starts, close together in the attack and
/// further apart in the body.
#[derive(Clone, Debug, PartialEq)]
pub struct TimbreDna {
    pub name: String,
    /// Amplitude of harmonics 1 to 48 over time, `0.0..=1.0`.
    pub harmonic_env: [[f32; HARMONICS]; DNA_FRAMES],
    /// Stiffness that stretches the partials: `f_k = k * f_0 * sqrt(1 + B * (k^2 - 1))`.
    /// Zero is purely harmonic, 0.001 is already glassy.
    pub harmonic_inharmonicity: f32,
    /// Level of the breath, rosin or air in 16 bands over time.
    pub noise_env: [[f32; NOISE_BANDS]; DNA_FRAMES],
    /// Spectrum of the pluck, strike or chiff at the very start of the note.
    pub attack_burst: [f32; NOISE_BANDS],
    /// Time in which that burst falls to a third, `5.0..=180.0`.
    pub attack_decay_ms: f32,
    /// Where the harmonic energy sits, from 0 (only the fundamental) to 1 (the top harmonic).
    pub brightness: f32,
}

impl TimbreDna {
    pub fn silent(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            harmonic_env: [[0.0; HARMONICS]; DNA_FRAMES],
            harmonic_inharmonicity: 0.0,
            noise_env: [[0.0; NOISE_BANDS]; DNA_FRAMES],
            attack_burst: [0.0; NOISE_BANDS],
            attack_decay_ms: 30.0,
            brightness: 0.0,
        }
    }

    /// Moment of a frame after the note starts, from 0 to [`DNA_SECONDS`].
    pub fn frame_seconds(frame: usize) -> f32 {
        let x = frame.min(DNA_FRAMES - 1) as f32 / (DNA_FRAMES - 1) as f32;
        DNA_SECONDS * x * x
    }

    pub fn archetype(a: Archetype) -> Self {
        let name = a.name();
        // Each closure takes the harmonic number or a frequency in hertz, and seconds.
        let mode_hz = |k: f32, b: f32| REFERENCE_HZ * k * (1.0 + b * (k * k - 1.0)).sqrt();
        let tail = |t: f32| ((2.5 - t) / 0.45).clamp(0.0, 1.0);
        match a {
            Archetype::BowedGlass => sculpt(
                name,
                0.00015,
                70.0,
                |k, t| {
                    let sway = 0.5 + 0.5 * (TAU * t / 1.9).cos();
                    let parity = if k as usize % 2 == 1 {
                        sway
                    } else {
                        1.0 - sway
                    };
                    let glint = 1.0 + 2.2 * peak(k * REFERENCE_HZ, 3100.0, 0.7);
                    rise(t, 0.06 + 0.012 * k) * k.powf(-0.85) * (0.55 + 0.45 * parity) * glint
                },
                |hz, t| 0.05 * peak(hz, 4200.0, 1.2) * rise(t, 0.03) * (0.6 + 0.4 * fall(t, 0.2)),
                |hz| 0.10 * peak(hz, 5200.0, 1.0),
            ),
            Archetype::ThroatChoir => sculpt(
                name,
                0.0,
                95.0,
                |k, t| {
                    let hz = k * REFERENCE_HZ;
                    let second = 1200.0 - 120.0 * fall(t, 0.25);
                    let throat = 0.05
                        + resonance(hz, 500.0, 90.0)
                        + 0.7 * resonance(hz, second, 110.0)
                        + 0.45 * resonance(hz, 2600.0, 160.0);
                    rise(t, 0.07) * k.powf(-0.9) * throat
                },
                |hz, t| {
                    0.045 * peak(hz, 2800.0, 1.4) * rise(t, 0.05)
                        + 0.05 * peak(hz, 1800.0, 1.5) * fall(t, 0.12)
                },
                |hz| 0.08 * peak(hz, 1500.0, 1.6),
            ),
            Archetype::BronzeReed => sculpt(
                name,
                0.00004,
                26.0,
                |k, t| {
                    let reed = if k as usize % 2 == 1 {
                        k.powf(-0.75)
                    } else {
                        0.16 * k.powf(-0.6) * (1.0 + 0.8 * rise(t, 0.6))
                    };
                    let metal = 1.0 + 1.6 * peak(k * REFERENCE_HZ, 1900.0, 0.5);
                    let bite = rise(t, 0.012) * (1.0 + 0.35 * fall(t, 0.05));
                    bite * reed * metal / (1.0 + (k / 26.0).powi(4))
                },
                |hz, t| 0.022 * peak(hz, 4500.0, 0.9) * rise(t, 0.01),
                |hz| 0.30 * peak(hz, 2400.0, 1.3),
            ),
            Archetype::SubOrgan => sculpt(
                name,
                0.0,
                45.0,
                |k, t| {
                    let pipe = match k as usize {
                        1 => 1.0,
                        2 => 0.82,
                        3 => 0.42,
                        4 => 0.5,
                        6 => 0.24,
                        8 => 0.2,
                        5 | 12 => 0.07,
                        10 | 16 => 0.05,
                        _ => 0.035 * k.powf(-1.2),
                    };
                    // The upper pipes speak first, the fundamental fills in behind them.
                    rise(t, 0.09 / k.sqrt()) * pipe
                },
                |hz, t| 0.03 * peak(hz, 600.0, 1.5) * rise(t, 0.04),
                |hz| 0.12 * peak(hz, 1100.0, 1.4),
            ),
            Archetype::PluckedMembrane => sculpt(
                name,
                0.0007,
                14.0,
                |k, t| {
                    let skin = 1.0 + 0.5 * peak(k * REFERENCE_HZ, 700.0, 0.8);
                    k.powf(-1.25) * skin * (-t * (2.4 + 1.1 * k)).exp()
                },
                |hz, t| 0.06 * peak(hz, 500.0, 2.0) * fall(t, 0.05),
                |hz| 0.32 * peak(hz, 700.0, 2.2),
            ),
            Archetype::VaporBrass => sculpt(
                name,
                0.0,
                55.0,
                |k, t| {
                    // The horn opens up as it gets louder.
                    let bloom = rise(t, 0.4);
                    rise(t, 0.16) * k.powf(-0.6) * (-k / (1.8 + 7.5 * bloom)).exp()
                },
                |hz, t| 0.025 * peak(hz, 1600.0, 1.4) * rise(t, 0.16),
                |hz| 0.05 * peak(hz, 900.0, 1.5),
            ),
            Archetype::IceMarimba => sculpt(
                name,
                0.0011,
                9.0,
                |k, t| {
                    // A tuned bar rings at 1, 4 and 10 times its fundamental.
                    let bar = match k as usize {
                        1 => fall(t, 0.38),
                        4 => 0.5 * fall(t, 0.16),
                        10 => 0.3 * fall(t, 0.075),
                        _ => 0.05 * k.powf(-0.5) * fall(t, 0.06),
                    };
                    bar + 0.07 * peak(k * REFERENCE_HZ, 5200.0, 0.5) * fall(t, 0.2)
                },
                |hz, t| 0.02 * peak(hz, 6000.0, 1.2) * fall(t, 0.03),
                |hz| 0.3 * peak(hz, 4200.0, 1.3),
            ),
            Archetype::ElectricBow => sculpt(
                name,
                0.0,
                120.0,
                |k, t| {
                    let hz = k * REFERENCE_HZ;
                    let body = 1.0 + 1.8 * peak(hz, 1150.0, 0.55);
                    let sing = 1.0 + 2.4 * rise(t, 0.9) * peak(hz, 3300.0, 0.9);
                    rise(t, 0.22) * k.powf(-0.8) * body * sing
                },
                |hz, _| 0.006 * peak(hz, 3000.0, 2.0),
                |hz| 0.015 * peak(hz, 2000.0, 1.5),
            ),
            Archetype::MidwestGuitar => {
                let mut dna = super::distilled_dna::MIDWEST_GUITAR.unpack();
                // Single-coil Fender Telecaster chime around harmonics 4..12.
                for f in 0..DNA_FRAMES {
                    for h in 3..14 {
                        dna.harmonic_env[f][h] = (dna.harmonic_env[f][h] * 1.45).min(1.0);
                    }
                }
                dna.brightness = (dna.brightness * 1.25).min(1.0);
                dna.finish(REFERENCE_HZ)
            }
            Archetype::BansuriFlute => {
                let mut dna = super::distilled_dna::BANSURI_FLUTE.unpack();
                // Authentic open cylindrical bamboo bore: luminous fundamental + strong 2nd
                // harmonic octave, hollow 3rd harmonic, and airy high embouchure breath.
                for f in 0..DNA_FRAMES {
                    let f0 = dna.harmonic_env[f][0];
                    if f0 > 0.01 {
                        dna.harmonic_env[f][1] = dna.harmonic_env[f][1].max((f0 * 0.68).min(1.0));
                        dna.harmonic_env[f][2] = (dna.harmonic_env[f][2]).min(f0 * 0.05);
                        dna.harmonic_env[f][3] = dna.harmonic_env[f][3].max((f0 * 0.14).min(1.0));
                    }
                    for b in 10..14 {
                        dna.noise_env[f][b] = dna.noise_env[f][b].max(0.085);
                    }
                }
                dna.brightness = dna.brightness.max(0.22);
                dna.finish(REFERENCE_HZ)
            }
            Archetype::LoversPad => {
                let mut dna = super::distilled_dna::LOVERS_PAD.unpack();
                // Warm Juno-106 24 dB/oct low-pass roll-off above the 3rd harmonic for dark Nordic glow.
                for f in 0..DNA_FRAMES {
                    for h in 3..HARMONICS {
                        let roll = (2.5 / h as f32).powf(2.1);
                        dna.harmonic_env[f][h] *= roll;
                    }
                    for b in 7..NOISE_BANDS {
                        dna.noise_env[f][b] *= 0.25;
                    }
                }
                dna.brightness = (dna.brightness * 0.5).clamp(0.05, 1.0);
                dna.finish(REFERENCE_HZ)
            }
            Archetype::ImagineSaw => super::distilled_dna::IMAGINE_SAW.unpack(),
            Archetype::SadnessPiano => super::distilled_dna::SADNESS_PIANO.unpack(),
            Archetype::BreathVoice => super::distilled_dna::BREATH_VOICE.unpack(),
            Archetype::ShamisenPluck => super::distilled_dna::SHAMISEN_PLUCK.unpack(),
            Archetype::WoodContact => Self::from_audio(
                name,
                &crate::neural_latent::organic_acoustic_texture(None, 57),
                Some(220.0),
            ),
            Archetype::LiquidMercury => sculpt(
                name,
                0.00026,
                17.0,
                |k, t| {
                    let ripple = match k as usize {
                        1 => return 0.72 + 0.28 * rise(t, 0.19),
                        2 => return 0.12 + 0.06 * rise(t, 0.26),
                        3 => return 0.10 + 0.26 * fall(t, 0.30),
                        5 | 7 | 11 | 13 | 17 | 19 | 23 => 1.0,
                        n if n % 2 == 1 => 0.19,
                        _ => 0.045,
                    };
                    let crest = 3.8 + 11.0 * fall(t, 0.14);
                    0.54 * ripple * k.powf(-0.36) * peak(k, crest, 0.73) * fall(t, 0.38)
                },
                |hz, t| 0.07 * peak(hz, 290.0 + 1400.0 * fall(t, 0.08), 0.54) * fall(t, 0.23),
                |hz| 0.26 * peak(hz, 365.0, 0.55) + 0.14 * peak(hz, 2540.0, 0.40),
            ),
            Archetype::ShatteredObsidian => {
                const B: f32 = 0.0028;
                sculpt(
                    name,
                    B,
                    8.5,
                    |k, t| {
                        let hz = mode_hz(k, B);
                        let slab = if k == 1.0 {
                            0.62 + 0.18 * fall(t, 0.22)
                        } else {
                            0.09 * k.powf(-1.3)
                        };
                        let rim = peak(hz, 3400.0, 0.20);
                        let edge = peak(hz, 6450.0, 0.19);
                        let rub = 0.60 + 0.40 * (TAU * 1.2 * t).cos();
                        slab + rim * (0.32 * fall(t, 0.18) + 0.22 * rise(t, 0.21))
                            + edge * (0.56 * fall(t, 0.047) + 0.13 * rise(t, 0.31) * rub)
                    },
                    |hz, t| 0.035 * peak(hz, 4600.0, 0.50) * rise(t, 0.17),
                    |hz| 0.50 * peak(hz, 7900.0, 0.55) + 0.15 * peak(hz, 3670.0, 0.40),
                )
            }
            Archetype::BioluminescentCoral => sculpt(
                name,
                0.0,
                112.0,
                |k, t| {
                    let hz = k * REFERENCE_HZ;
                    let tide = 0.5 - 0.5 * (TAU * 0.56 * t).cos();
                    let low = resonance(hz, 340.0, 145.0);
                    let high = resonance(hz, 1450.0, 210.0);
                    (0.14 + 0.86 * rise(t, 0.31))
                        * (0.025 * k.powf(-0.65)
                            + 0.68 * (1.0 - 0.52 * tide) * low
                            + (0.09 + 1.04 * tide) * high)
                },
                |hz, t| {
                    let bubbles = 0.5 + 0.5 * (TAU * 0.91 * t + 0.7).cos();
                    0.038 * peak(hz, 375.0, 0.66)
                        + 0.085 * bubbles.powi(2) * peak(hz, 620.0 + 470.0 * bubbles, 0.49)
                },
                |hz| 0.064 * peak(hz, 375.0, 0.62),
            ),
            Archetype::FerrofluidChoir => sculpt(
                name,
                0.0,
                67.0,
                |k, t| {
                    let n = k as usize;
                    let hz = k * REFERENCE_HZ;
                    let field = 0.5 - 0.5 * (TAU * 0.46 * t).cos();
                    let vowel = 1.10 * resonance(hz, 310.0 + 455.0 * field, 132.0)
                        + 1.36 * resonance(hz, 2350.0 - 1250.0 * field, 178.0);
                    let satin = 0.40 * peak(hz, 4300.0 + 520.0 * field, 0.31);
                    let spike = if n.is_multiple_of(6) {
                        1.0 + 0.45 * rise(t, 0.8)
                    } else {
                        1.0
                    };
                    (0.10 + 0.90 * rise(t, 0.10)) * k.powf(-0.46) * (0.075 + vowel + satin) * spike
                },
                |hz, t| 0.041 * peak(hz, 5600.0, 0.56) * (0.65 + 0.35 * (TAU * 0.46 * t).cos()),
                |hz| 0.11 * peak(hz, 3480.0, 0.50),
            ),
            Archetype::SolarBrassHarp => {
                const B: f32 = 0.000075;
                sculpt(
                    name,
                    B,
                    12.0,
                    |k, t| {
                        let hz = mode_hz(k, B);
                        let position = if (k as usize).is_multiple_of(5) {
                            0.0
                        } else {
                            (TAU * k / 10.0).sin().abs()
                        };
                        let wire =
                            1.30 * position * k.powf(-1.23) * fall(t, 0.61 / (1.0 + 0.12 * k));
                        let u = (t - 0.14).max(0.0);
                        let dish = rise(u, 0.16).powi(2) * fall(u, 0.58);
                        tail(t)
                            * (wire
                                + dish
                                    * (0.57 * peak(hz, 1090.0, 0.36)
                                        + 0.29 * peak(hz, 2240.0, 0.32)))
                    },
                    |hz, t| {
                        tail(t) * 0.024 * peak(hz, 1740.0, 0.67) * rise(t, 0.23) * fall(t, 0.63)
                    },
                    |hz| 0.29 * peak(hz, 3650.0, 0.58) + 0.10 * peak(hz, 1080.0, 0.48),
                )
            }
            Archetype::CryoBell => sculpt(
                name,
                89.0 / 232_320.0,
                24.0,
                |k, t| {
                    let (level, seconds) = match k as usize {
                        1 => (0.92, 1.32),
                        3 => (0.64, 0.99),
                        5 => (0.39, 0.72),
                        7 => (0.23, 0.52),
                        11 => (0.15, 0.31),
                        _ => return 0.0,
                    };
                    tail(t) * level * fall(t, seconds)
                },
                |hz, t| tail(t) * 0.029 * peak(hz, 10800.0, 0.38) * rise(t, 0.078) * fall(t, 0.40),
                |hz| 0.12 * peak(hz, 7950.0, 0.40),
            ),
            Archetype::MyceliumStrings => sculpt(
                name,
                0.000018,
                39.0,
                |k, t| {
                    let (delay, strength) = match k as usize {
                        3 | 6 | 12 => (0.13, 0.89),
                        5 | 10 | 20 => (0.46, 1.17),
                        7 | 14 | 28 => (0.91, 1.35),
                        _ => (0.0, 0.0),
                    };
                    let u = (t - delay).max(0.0);
                    let branch = strength * rise(u, 0.12) * (0.33 + 0.67 * fall(u, 0.64));
                    let trunk = if k == 1.0 {
                        0.67 + 0.20 * fall(t, 0.24)
                    } else {
                        0.31 * k.powf(-1.2) * (0.43 + 0.57 * fall(t, 0.28))
                    };
                    trunk + branch * k.powf(-0.52)
                },
                |hz, t| {
                    0.027 * peak(hz, 795.0, 0.81) + 0.041 * peak(hz, 2550.0, 0.57) * fall(t, 0.13)
                },
                |hz| 0.13 * peak(hz, 805.0, 0.72),
            ),
            Archetype::QuantumCello => sculpt(
                name,
                0.0,
                48.0,
                |k, t| {
                    let hz = k * REFERENCE_HZ;
                    let wood = k.powf(-0.54)
                        * (0.12
                            + 0.59 * resonance(hz, 240.0, 100.0)
                            + 1.05 * resonance(hz, 520.0, 145.0)
                            + 1.28 * resonance(hz, 1850.0, 235.0));
                    let beat = 0.5 + 0.5 * (TAU * 1.35 * t).cos();
                    let family = match k as usize {
                        4 | 8 | 16 => beat,
                        6 | 12 | 24 => 1.0 - beat,
                        _ => 0.0,
                    };
                    (0.12 + 0.88 * rise(t, 0.062))
                        * (wood + 1.13 * rise(t, 0.14) * family * k.powf(-0.62))
                },
                |hz, t| {
                    0.018 * peak(hz, 3330.0, 0.81) + 0.074 * peak(hz, 2250.0, 0.61) * fall(t, 0.11)
                },
                |hz| 0.23 * peak(hz, 2750.0, 0.64),
            ),
        }
    }

    /// Read the timbre of any stereo 48 kHz sound.
    ///
    /// Without `root_hz` the pitch is found by autocorrelation, kept within 55 to 1760 Hz,
    /// and taken as 220 Hz for a sound without pitch. Partials that stiffness has stretched,
    /// as in bells and bars, are followed and the stiffness is kept. The trajectory follows
    /// the sound in real time for [`DNA_SECONDS`]; where the sound has ended, so has the DNA.
    pub fn from_audio(name: &str, frames: &[Frame], root_hz: Option<f32>) -> Self {
        let mut dna = Self::silent(name);
        let signal = active_mono(frames);
        if signal.is_empty() {
            return dna;
        }
        let body = Body::of(&signal);
        let given = root_hz
            .filter(|hz| hz.is_finite() && *hz > 0.0)
            .map(|hz| hz.clamp(MIN_ROOT_HZ, MAX_ROOT_HZ));
        let (root, stiffness) = match (&body, given.or(body.as_ref().and_then(Body::period_hz))) {
            (Some(body), Some(hz)) => {
                let (tuned, stiffness) = body.tune(hz);
                (given.unwrap_or(tuned), stiffness)
            }
            (_, hz) => (hz.unwrap_or(FALLBACK_HZ), 0.0),
        };
        dna.harmonic_inharmonicity = stiffness;
        let period = RATE / root;
        let mut analyzer = Analyzer::new();

        // Eight periods separate the harmonics from what lies between them. That is too
        // slow to follow an attack, so the level of each frame comes from a short stretch.
        let window = hann(((8.0 * period).round() as usize).clamp(1024, ANALYSIS_FFT));
        let half_width = (2.0 * RATE / window.len() as f32).min(0.3 * root);
        let reach = (0.5 * period).max(0.002 * RATE) as usize;
        for frame in 0..DNA_FRAMES {
            let center = (Self::frame_seconds(frame) * RATE) as usize;
            if center >= signal.len() {
                break;
            }
            let begin = center as isize - (window.len() / 2) as isize;
            let energy = analyzer.transform(&signal, begin, &window);
            let (harmonics, noise) = analyzer.split(root, stiffness, half_width, energy, 0.012);
            let seen = 0.5
                * harmonics
                    .iter()
                    .chain(&noise)
                    .map(|amp| amp * amp)
                    .sum::<f32>();
            let near = &signal[center.saturating_sub(reach)..(center + reach).min(signal.len())];
            let heard = near.iter().map(|x| x * x).sum::<f32>() / (2 * reach) as f32;
            let gain = if seen > 1e-14 {
                (heard / seen).sqrt()
            } else {
                0.0
            };
            dna.harmonic_env[frame] = harmonics.map(|amp| amp * gain);
            dna.noise_env[frame] = noise.map(|amp| amp * gain);
        }

        // The burst is the noise of the first 35 ms, weighted towards the very start.
        let length = ((BURST_SECONDS * RATE) as usize).min(signal.len());
        let window: Vec<f32> = (0..length)
            .map(|i| (FRAC_PI_2 * i as f32 / length as f32).cos().powi(2))
            .collect();
        let energy = analyzer.transform(&signal, 0, &window);
        let half_width = (1.5 * RATE / length as f32).min(0.3 * root);
        let (_, mut burst) = analyzer.split(root, stiffness, half_width, energy, 0.03);
        dna.attack_decay_ms = strike_decay_ms(&signal, period);
        let decay_samples = dna.attack_decay_ms * 0.001 * RATE;

        // The window averaged a falling burst: scale back to its level at the start, then
        // take it out of the noise frames so the attack is not played twice.
        let faded = window
            .iter()
            .enumerate()
            .map(|(i, w)| w * w * (-2.0 * i as f32 / decay_samples).exp())
            .sum::<f32>()
            / window.iter().map(|w| w * w).sum::<f32>().max(1e-9);
        for amp in &mut burst {
            *amp /= faded.max(1e-4).sqrt();
        }
        for frame in 0..DNA_FRAMES {
            let fade = (-Self::frame_seconds(frame) * RATE / decay_samples).exp();
            for (noise, burst) in dna.noise_env[frame].iter_mut().zip(&burst) {
                let burst = burst * fade;
                *noise = (*noise * *noise - burst * burst).max(0.0).sqrt();
            }
        }
        dna.attack_burst = burst;
        dna.finish(root)
    }

    /// Bring a DNA to the shared loudness and measure its brightness. One gain for the whole
    /// sound, so its own dynamics stay as they are.
    fn finish(mut self, root_hz: f32) -> Self {
        let tidy = |amp: &mut f32| *amp = if amp.is_finite() { amp.max(0.0) } else { 0.0 };
        self.harmonic_env.iter_mut().flatten().for_each(tidy);
        self.noise_env.iter_mut().flatten().for_each(tidy);
        self.attack_burst.iter_mut().for_each(tidy);

        let (mut power, mut loud) = (0.0f32, 0.0f32);
        let (mut weighted, mut total) = (0.0f32, 0.0f32);
        for (harmonics, noise) in self.harmonic_env.iter().zip(&self.noise_env) {
            let (mut frame_power, mut frame_loud) = (0.0, 0.0);
            for (k, amp) in harmonics.iter().enumerate() {
                let energy = amp * amp;
                frame_power += energy;
                frame_loud += energy * ear(root_hz * (k + 1) as f32);
                weighted += energy * ((k + 1) as f32).log2();
                total += energy;
            }
            for (band, amp) in noise.iter().enumerate() {
                frame_power += amp * amp;
                frame_loud += amp * amp * ear(noise_band_hz(band));
            }
            power = power.max(frame_power);
            loud = loud.max(frame_loud);
        }
        if power > 0.0 {
            let gain = (1.0 / power.sqrt()).min(LOUDNESS / loud.sqrt().max(1e-9));
            let scale = |amp: &mut f32| *amp = (*amp * gain).min(1.0);
            self.harmonic_env.iter_mut().flatten().for_each(scale);
            self.noise_env.iter_mut().flatten().for_each(scale);
            self.attack_burst.iter_mut().for_each(scale);
        }
        self.brightness = if total > 0.0 {
            weighted / total / (HARMONICS as f32).log2()
        } else {
            0.0
        };
        self
    }
}

/// A bump one `octaves` wide (as a standard deviation) around `center` hertz.
fn peak(hz: f32, center: f32, octaves: f32) -> f32 {
    let distance = (hz / center).log2() / octaves;
    (-0.5 * distance * distance).exp()
}

fn resonance(hz: f32, center: f32, width: f32) -> f32 {
    let distance = (hz - center) / width;
    1.0 / (1.0 + distance * distance)
}

fn rise(seconds: f32, time: f32) -> f32 {
    1.0 - (-seconds / time).exp()
}

fn fall(seconds: f32, time: f32) -> f32 {
    (-seconds / time).exp()
}

fn sculpt(
    name: &str,
    inharmonicity: f32,
    attack_decay_ms: f32,
    harmonic: impl Fn(f32, f32) -> f32,
    noise: impl Fn(f32, f32) -> f32,
    burst: impl Fn(f32) -> f32,
) -> TimbreDna {
    let mut dna = TimbreDna::silent(name);
    dna.harmonic_inharmonicity = inharmonicity;
    dna.attack_decay_ms = attack_decay_ms;
    for frame in 0..DNA_FRAMES {
        let seconds = TimbreDna::frame_seconds(frame);
        for (k, amp) in dna.harmonic_env[frame].iter_mut().enumerate() {
            *amp = harmonic((k + 1) as f32, seconds);
        }
        for (band, amp) in dna.noise_env[frame].iter_mut().enumerate() {
            *amp = noise(noise_band_hz(band), seconds);
        }
    }
    for (band, amp) in dna.attack_burst.iter_mut().enumerate() {
        *amp = burst(noise_band_hz(band));
    }
    dna.finish(REFERENCE_HZ)
}

/// Find the pitch of a sound, or `None` when it has none. Range 55 to 1760 Hz.
pub fn detect_root_hz(frames: &[Frame]) -> Option<f32> {
    let body = Body::of(&active_mono(frames))?;
    body.period_hz().map(|hz| body.tune(hz).0)
}

/// Where stiffness puts partial `k` of a tone at `root` hertz.
fn partial_hz(root: f32, stiffness: f32, k: f32) -> f32 {
    k * root * (1.0 + stiffness * (k * k - 1.0)).sqrt()
}

/// Time in milliseconds in which the strike of a sound falls to 1/e. Taking each period
/// away from the one before removes the steady tone and leaves the noise and the strike,
/// sample by sample, which no spectrum fine enough to tell the harmonics apart can do.
/// Stiff partials do not repeat per period and stay in, so a bell reads longer than it is.
fn strike_decay_ms(signal: &[f32], period: f32) -> f32 {
    const HOP: usize = crate::SAMPLE_RATE as usize / 1000;
    let whole = period as usize;
    let ahead = |n: usize| lerp(signal[n + whole], signal[n + whole + 1], period.fract());
    let hops = (signal.len().saturating_sub(whole + 2) / HOP)
        .saturating_sub(1)
        .min(400);
    let energy: Vec<f32> = (0..hops)
        .map(|hop| {
            (hop * HOP..(hop + 2) * HOP)
                .map(|n| (signal[n] - ahead(n)).powi(2))
                .sum()
        })
        .collect();
    let top = (0..hops.min(100))
        .max_by(|&a, &b| energy[a].total_cmp(&energy[b]))
        .unwrap_or(0);
    let e2 = std::f32::consts::E.powi(2);
    (top + 1..hops)
        .find(|&hop| energy[hop] * e2 < energy[top])
        .map_or(180.0, |hop| ((hop - top) as f32).clamp(5.0, 180.0))
}

/// The sounding part of a recording as one channel, from the first to the last sample
/// within 40 dB of its peak. Empty for silence.
fn active_mono(frames: &[Frame]) -> Vec<f32> {
    let mono: Vec<f32> = frames
        .iter()
        .map(|frame| 0.5 * (frame[0] + frame[1]))
        .map(|x| if x.is_finite() { x } else { 0.0 })
        .collect();
    let top = mono.iter().fold(0.0f32, |top, x| top.max(x.abs()));
    if top < 1e-5 {
        return Vec::new();
    }
    let gate = 0.01 * top;
    let start = mono.iter().position(|x| x.abs() > gate).unwrap_or(0);
    let end = mono
        .iter()
        .rposition(|x| x.abs() > gate)
        .map_or(mono.len(), |last| last + 1);
    mono[start..end].to_vec()
}

fn hann(length: usize) -> Vec<f32> {
    (0..length)
        .map(|i| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / length as f32).cos())
        .collect()
}

struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    bins: Vec<Complex32>,
}

impl Analyzer {
    fn new() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(ANALYSIS_FFT),
            bins: vec![Complex32::new(0.0, 0.0); ANALYSIS_FFT],
        }
    }

    /// Transform `signal` under `window`, whose first sample lies at `begin`. Returns the
    /// energy of the window.
    fn transform(&mut self, signal: &[f32], begin: isize, window: &[f32]) -> f32 {
        self.bins.fill(Complex32::new(0.0, 0.0));
        let mut energy = 0.0;
        for (i, (bin, w)) in self.bins.iter_mut().zip(window).enumerate() {
            energy += w * w;
            let at = begin + i as isize;
            if at >= 0 && (at as usize) < signal.len() {
                bin.re = signal[at as usize] * w;
            }
        }
        self.fft.process(&mut self.bins);
        energy
    }

    /// Divide the last transform into the amplitudes of the partials of `root` and the
    /// noise between them. A band whose bins are partly taken by partials is assumed to
    /// carry the same noise under them. `leak` is the share of the harmonic level that a
    /// window spills between the partials and that is therefore not noise.
    fn split(
        &self,
        root: f32,
        stiffness: f32,
        half_width: f32,
        window_energy: f32,
        leak: f32,
    ) -> ([f32; HARMONICS], [f32; NOISE_BANDS]) {
        let bin_hz = RATE / ANALYSIS_FFT as f32;
        let mut harmonics = [0.0f32; HARMONICS];
        let mut noise = [0.0f32; NOISE_BANDS];
        let mut bins = [[0u32; 2]; NOISE_BANDS];
        for (bin, value) in self.bins[..ANALYSIS_FFT / 2].iter().enumerate() {
            let hz = bin as f32 * bin_hz;
            if !(20.0..=0.45 * RATE).contains(&hz) {
                continue;
            }
            let band = noise_band_of(hz);
            bins[band][0] += 1;
            // The partial nearest to this bin: `partial_hz` solved for k.
            let ratio = hz / root;
            let k = if stiffness > 0.0 {
                let plain = 1.0 - stiffness;
                let square = (plain * plain + 4.0 * stiffness * ratio * ratio).sqrt() - plain;
                (square / (2.0 * stiffness)).sqrt().round()
            } else {
                ratio.round()
            };
            if (1.0..=HARMONICS as f32).contains(&k)
                && (hz - partial_hz(root, stiffness, k)).abs() <= half_width
            {
                harmonics[k as usize - 1] += value.norm_sqr();
            } else {
                noise[band] += value.norm_sqr();
                bins[band][1] += 1;
            }
        }
        // A sine of amplitude A leaves A^2 / 4 times the window energy in its lobe.
        let scale = 4.0 / (ANALYSIS_FFT as f32 * window_energy.max(1e-9));
        for amp in &mut harmonics {
            *amp = (*amp * scale).sqrt();
        }
        let spill = leak * harmonics.iter().map(|amp| amp * amp).sum::<f32>().sqrt();
        for (amp, [all, between]) in noise.iter_mut().zip(bins) {
            let whole = *amp * all as f32 / between.max(1) as f32;
            *amp = ((whole * scale).sqrt() - spill).max(0.0);
        }
        (harmonics, noise)
    }
}

/// A sound just past its attack: its power spectrum, and how much it is like itself a
/// number of samples later.
struct Body {
    power: Vec<f32>,
    likeness: Vec<f32>,
}

impl Body {
    const SPAN: usize = 8192;
    const SIZE: usize = 2 * Self::SPAN;
    const BIN_HZ: f32 = RATE / Self::SIZE as f32;

    fn of(signal: &[f32]) -> Option<Self> {
        let skip = (signal.len().saturating_sub(Self::SPAN) / 2).min((0.05 * RATE) as usize);
        let segment = &signal[skip..(skip + Self::SPAN).min(signal.len())];
        if segment.len() < 512 {
            return None;
        }
        let window = hann(segment.len());
        let mut planner = FftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(Self::SIZE);
        let inverse = planner.plan_fft_inverse(Self::SIZE);
        let correlate = |values: &mut dyn Iterator<Item = f32>| {
            let mut bins: Vec<Complex32> = values.map(|x| Complex32::new(x, 0.0)).collect();
            bins.resize(Self::SIZE, Complex32::new(0.0, 0.0));
            forward.process(&mut bins);
            let power: Vec<f32> = bins.iter().map(|bin| bin.norm_sqr()).collect();
            for (bin, power) in bins.iter_mut().zip(&power) {
                *bin = Complex32::new(*power, 0.0);
            }
            inverse.process(&mut bins);
            let lags: Vec<f32> = bins.iter().map(|bin| bin.re).collect();
            (power, lags)
        };
        let (mut power, lags) = correlate(&mut segment.iter().zip(&window).map(|(x, w)| x * w));
        // Dividing by the window's own correlation makes every period of a steady tone equal.
        let (_, taper) = correlate(&mut window.iter().copied());
        if lags[0] <= 0.0 {
            return None;
        }
        let longest = ((RATE / MIN_ROOT_HZ).ceil() as usize).min(segment.len() / 2);
        let likeness = (0..=longest + 1)
            .map(|lag| lags[lag] / lags[0] * taper[0] / taper[lag].max(1e-9))
            .collect();
        power.truncate(Self::SIZE / 2 + 1);
        Some(Self { power, likeness })
    }

    /// Pitch by autocorrelation: the shortest period after which the sound repeats nearly
    /// as well as after the best one.
    fn period_hz(&self) -> Option<f32> {
        let like = &self.likeness;
        let lags = (RATE / MAX_ROOT_HZ).floor() as usize..like.len() - 1;
        let is_peak = |lag: &usize| like[*lag] > like[lag - 1] && like[*lag] >= like[lag + 1];
        let best = lags
            .clone()
            .filter(is_peak)
            .map(|lag| like[lag])
            .fold(0.0f32, f32::max);
        if best < 0.4 {
            return None;
        }
        let lag = lags.filter(is_peak).find(|&lag| like[lag] >= 0.9 * best)?;
        let bend = like[lag - 1] - 2.0 * like[lag] + like[lag + 1];
        let shift = if bend < 0.0 {
            (0.5 * (like[lag - 1] - like[lag + 1]) / bend).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        Some(RATE / (lag as f32 + shift))
    }

    /// Sharpen a pitch on the peaks of the spectrum and find the stiffness that puts the
    /// most energy on the partials. Returns hertz and stiffness.
    fn tune(&self, mut hz: f32) -> (f32, f32) {
        let power_at = |hz: f32| {
            let place = hz / Self::BIN_HZ;
            let bin = place as usize;
            if hz > 0.45 * RATE || bin + 1 >= self.power.len() {
                0.0
            } else {
                lerp(self.power[bin], self.power[bin + 1], place.fract())
            }
        };
        let fit = |hz: f32, stiffness: f32| {
            (1..=HARMONICS)
                .map(|k| power_at(partial_hz(hz, stiffness, k as f32)))
                .sum::<f32>()
        };
        let mut stiffness = 0.0;
        // Pitch and stiffness lean on each other, so settle them in turns.
        for _ in 0..4 {
            // Try forty values from 0.00001 to 0.005, then close in on the best.
            let (mut low, mut high) = (1e-5f32, 5e-3f32);
            let wide = |i: usize| low * (high / low).powf(i as f32 / 39.0);
            let best = (0..40)
                .max_by(|&a, &b| fit(hz, wide(a)).total_cmp(&fit(hz, wide(b))))
                .unwrap_or(0);
            (low, high) = (wide(best.saturating_sub(1)), wide((best + 1).min(39)));
            for _ in 0..3 {
                let near = |i: usize| lerp(low, high, i as f32 / 8.0);
                let best = (0..=8)
                    .max_by(|&a, &b| fit(hz, near(a)).total_cmp(&fit(hz, near(b))))
                    .unwrap_or(4);
                (low, high) = (near(best.saturating_sub(1)), near((best + 1).min(8)));
            }
            let found = 0.5 * (low + high);
            stiffness = if fit(hz, found) > 1.01 * fit(hz, 0.0) {
                found
            } else {
                0.0
            };

            let (mut sum, mut weight) = (0.0f32, 0.0f32);
            for k in 1..=24 {
                let target = partial_hz(hz, stiffness, k as f32);
                if target > 5000.0 {
                    break;
                }
                let reach = ((0.04 * target).min(0.4 * hz) / Self::BIN_HZ).max(2.0) as usize;
                let center = (target / Self::BIN_HZ).round() as usize;
                let range =
                    center.saturating_sub(reach).max(1)..=(center + reach).min(Self::SIZE / 2 - 1);
                let Some(top) = range.max_by(|&a, &b| self.power[a].total_cmp(&self.power[b]))
                else {
                    continue;
                };
                let log = |bin: usize| (self.power[bin] + 1e-20).ln();
                let bend = log(top - 1) - 2.0 * log(top) + log(top + 1);
                let shift = if bend < 0.0 {
                    (0.5 * (log(top - 1) - log(top + 1)) / bend).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                // Each partial votes for the root it implies, with its energy.
                let implied = (top as f32 + shift) * Self::BIN_HZ * hz / target;
                sum += self.power[top] * implied;
                weight += self.power[top];
            }
            if weight > 0.0 {
                hz = sum / weight;
            }
        }
        (hz.clamp(MIN_ROOT_HZ, MAX_ROOT_HZ), stiffness)
    }
}

/// Path the morph point walks by itself around `morph_x`, `morph_y`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OrbitShape {
    Off,
    #[default]
    Lissajous,
    Figure8,
    /// A slow, smooth wander between random points.
    Drift,
    /// A Lorenz attractor: never the same lap twice.
    Chaos,
}

/// Which corner lends its attack when `attack_graft` is turned up. `Morph` keeps the attack
/// of the morphed sound itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AttackCorner {
    Morph,
    #[default]
    A,
    B,
    C,
    D,
}

/// The knobs of Chimera. Out-of-range and non-finite values are pulled into range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChimeraParams {
    /// `0.0..=1.0`: left (A, C) to right (B, D).
    pub morph_x: f32,
    /// `0.0..=1.0`: top (A, B) to bottom (C, D).
    pub morph_y: f32,
    /// `0.0..=1.0`: how far the attack is taken from `attack_corner` instead of the morph.
    pub attack_graft: f32,
    pub attack_corner: AttackCorner,
    /// `-1.0..=1.0`: bends the partials to `f_k = f_0 * k^(1 + 0.42 * body_warp)`.
    pub body_warp: f32,
    /// `-24.0..=24.0` semitones: moves the spectral envelope, not the pitch.
    pub formant_shift: f32,
    /// `0.0..=1.0`: amount of noise. 0.35 is the balance of the sound itself.
    pub breath: f32,
    /// `0.0..=8.0` laps per second of the orbit.
    pub orbit_rate_hz: f32,
    /// `0.0..=1.0`: reach of the orbit. 1.0 spans the whole pad from its center.
    pub orbit_depth: f32,
    pub orbit_shape: OrbitShape,
    /// `0.0..=1.0`: every partial drifts in pitch and place by itself.
    pub mutate: f32,
    /// `0.0..=1.0`: odd and even harmonics and noise bands lean left and right.
    pub stereo_spread: f32,
    /// `0.0..=5000.0`
    pub attack_ms: f32,
    /// `0.0..=10000.0`
    pub decay_ms: f32,
    /// `0.0..=1.0`
    pub sustain: f32,
    /// `0.0..=10000.0`
    pub release_ms: f32,
    /// `80.0..=20000.0`
    pub cutoff_hz: f32,
    /// `0.5..=8.0`
    pub resonance: f32,
    /// `0.0..=1000.0`: time a new note takes to arrive from the pitch of the one before.
    pub glide_ms: f32,
    /// Number of envelope bands borrowed from the left corners. Zero disables it.
    pub faces: usize,
}

impl Default for ChimeraParams {
    fn default() -> Self {
        Self {
            morph_x: 0.5,
            morph_y: 0.5,
            attack_graft: 0.0,
            attack_corner: AttackCorner::A,
            body_warp: 0.0,
            formant_shift: 0.0,
            breath: 0.35,
            orbit_rate_hz: 0.25,
            orbit_depth: 0.0,
            orbit_shape: OrbitShape::Lissajous,
            mutate: 0.0,
            stereo_spread: 0.55,
            attack_ms: 2.0,
            decay_ms: 300.0,
            sustain: 1.0,
            release_ms: 260.0,
            cutoff_hz: 16_000.0,
            resonance: FRAC_1_SQRT_2,
            glide_ms: 0.0,
            faces: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
    fn bipolar(&mut self) -> f32 {
        2.0 * self.unit() - 1.0
    }
}

/// A DNA made ready to interpolate: the shape of every frame as logarithms, apart from its
/// level, so a morph moves the timbre and the loudness separately.
struct Corner {
    dna: Arc<TimbreDna>,
    log_shape: [[f32; HARMONICS]; DNA_FRAMES],
    level: [f32; DNA_FRAMES],
    noise: [[f32; NOISE_BANDS]; DNA_FRAMES],
    burst: [f32; NOISE_BANDS],
    decay_s: f32,
    inharmonicity: f32,
}

impl Corner {
    fn new(dna: Arc<TimbreDna>) -> Self {
        let harmonics = dna.harmonic_env.map(|frame| frame.map(clean));
        let level = harmonics.map(|frame| frame.iter().map(|amp| amp * amp).sum::<f32>().sqrt());
        let loudest = level.iter().fold(0.0f32, |top, x| top.max(*x));
        // A frame that has all but died away has no timbre of its own. It keeps the timbre
        // of the nearest sounding frame, so morphing into a decayed pluck stays in tune.
        let sounds = |frame: usize| level[frame] > 0.001 * loudest;
        let mut log_shape = [[(HARMONICS as f32).sqrt().recip().ln(); HARMONICS]; DNA_FRAMES];
        let mut source = (0..DNA_FRAMES).find(|&frame| sounds(frame));
        for (frame, shape) in log_shape.iter_mut().enumerate() {
            if sounds(frame) {
                source = Some(frame);
            }
            if let Some(source) = source {
                *shape = harmonics[source].map(|amp| (amp / level[source]).max(FLOOR).ln());
            }
        }
        Self {
            log_shape,
            level,
            noise: dna.noise_env.map(|frame| frame.map(clean)),
            burst: dna.attack_burst.map(clean),
            decay_s: bounded(dna.attack_decay_ms, 5.0, 180.0, 30.0) * 0.001,
            inharmonicity: bounded(dna.harmonic_inharmonicity, 0.0, 0.05, 0.0),
            dna,
        }
    }
}

/// The hybrid at one moment of a note.
struct Hybrid {
    /// Harmonic amplitudes with a total energy of one.
    amps: [f32; HARMONICS],
    level: f32,
    noise: [f32; NOISE_BANDS],
}

fn corner_weights(x: f32, y: f32) -> [f32; 4] {
    [(1.0 - x) * (1.0 - y), x * (1.0 - y), (1.0 - x) * y, x * y]
}

/// Interpolate the four corners. The harmonic shape is averaged in logarithms, which turns
/// one spectrum into the other instead of laying them over each other. The level and the
/// noise are averaged as they are, so the morph never dips in volume. `formant_inv` then
/// reads the harmonic envelope at another scale, which moves the formants under the pitch.
fn hybrid(corners: &[Corner], weights: &[f32; 4], seconds: f32, formant_inv: f32) -> Hybrid {
    let position = (DNA_FRAMES - 1) as f32 * (seconds / DNA_SECONDS).clamp(0.0, 1.0).sqrt();
    let first = (position as usize).min(DNA_FRAMES - 2);
    let blend = position - first as f32;
    let mut logs = [0.0f32; HARMONICS];
    let mut level = 0.0;
    let mut noise = [0.0f32; NOISE_BANDS];
    for (corner, &weight) in corners.iter().zip(weights) {
        if weight <= 0.0 {
            continue;
        }
        let (from, to) = (&corner.log_shape[first], &corner.log_shape[first + 1]);
        for ((log, a), b) in logs.iter_mut().zip(from).zip(to) {
            *log += weight * lerp(*a, *b, blend);
        }
        level += weight * lerp(corner.level[first], corner.level[first + 1], blend);
        let (from, to) = (&corner.noise[first], &corner.noise[first + 1]);
        for ((noise, a), b) in noise.iter_mut().zip(from).zip(to) {
            *noise += weight * lerp(*a, *b, blend);
        }
    }
    let top = (HARMONICS - 1) as f32;
    let mut amps = [0.0f32; HARMONICS];
    let mut energy = 0.0;
    for (k, amp) in amps.iter_mut().enumerate() {
        let source = (k + 1) as f32 * formant_inv - 1.0;
        let log = if source <= 0.0 {
            logs[0]
        } else if source >= top {
            // Above the last harmonic the envelope keeps falling.
            logs[HARMONICS - 1] - 0.25 * (source - top)
        } else {
            let below = source as usize;
            lerp(logs[below], logs[below + 1], source - below as f32)
        };
        *amp = log.exp();
        energy += *amp * *amp;
    }
    let norm = energy.max(1e-20).sqrt().recip();
    Hybrid {
        amps: amps.map(|amp| amp * norm),
        level,
        noise,
    }
}

/// Everything the voices share during one control tick.
struct Tick {
    weights: [f32; 4],
    envelope_weights: [f32; 4],
    faces: usize,
    attack_weights: [f32; 4],
    graft: f32,
    graft_s: f32,
    burst: [f32; NOISE_BANDS],
    burst_s: f32,
    ratio: [f32; HARMONICS],
    formant_inv: f32,
    breath: f32,
    mutate: f32,
    spread: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    glide_s: f32,
    bend: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Attack,
    Decay,
    Release,
}

/// Eight partials side by side, so the sample loop runs as plain vector arithmetic. A
/// partial is a unit vector that turns by (`cos`, `sin`) each sample: a phase that never
/// jumps, however its frequency moves.
#[derive(Clone, Copy)]
struct Lane {
    re: [f32; LANE],
    im: [f32; LANE],
    cos: [f32; LANE],
    sin: [f32; LANE],
    left: [f32; LANE],
    right: [f32; LANE],
    left_step: [f32; LANE],
    right_step: [f32; LANE],
}

impl Lane {
    const REST: Lane = Lane {
        re: [1.0; LANE],
        im: [0.0; LANE],
        cos: [1.0; LANE],
        sin: [0.0; LANE],
        left: [0.0; LANE],
        right: [0.0; LANE],
        left_step: [0.0; LANE],
        right_step: [0.0; LANE],
    };
}

#[derive(Clone)]
struct Voice {
    contour: crate::samaveda::OrnamentGate,
    active: bool,
    held: bool,
    sustained: bool,
    ending: bool,
    stage: Stage,
    pitch: u8,
    /// Pitch in semitones with the cents folded in.
    note: f64,
    /// Semitones the note starts away from its pitch when gliding.
    glide_from: f64,
    velocity: f32,
    envelope: f32,
    age: u64,
    lanes: [Lane; HARMONICS / LANE],
    /// Partials that are sounding or fading, rounded up to whole lanes when rendering.
    count: usize,
    detune: [[f32; 2]; HARMONICS],
    scatter: [[f32; 2]; HARMONICS],
    filter: Svf,
    last: Frame,
    cut: Frame,
    cut_left: u64,
}

impl Voice {
    fn idle() -> Self {
        Self {
            contour: Default::default(),
            active: false,
            held: false,
            sustained: false,
            ending: false,
            stage: Stage::Release,
            pitch: 0,
            note: 0.0,
            glide_from: 0.0,
            velocity: 0.0,
            envelope: 0.0,
            age: 0,
            lanes: [Lane::REST; HARMONICS / LANE],
            count: 0,
            detune: [[0.0; 2]; HARMONICS],
            scatter: [[0.0; 2]; HARMONICS],
            filter: Svf::default(),
            last: [0.0; 2],
            cut: [0.0; 2],
            cut_left: 0,
        }
    }

    /// Take this voice for a new note. A note still sounding here fades from its last
    /// sample, so stealing a voice does not click.
    fn start(&mut self, pitch: u8, note: f64, glide_from: f64, velocity: f32, rng: &mut Rng) {
        if self.active {
            self.cut = self.last;
            self.cut_left = TRANSITION;
        }
        self.active = true;
        self.held = true;
        self.sustained = false;
        self.ending = false;
        self.stage = Stage::Attack;
        self.pitch = pitch;
        self.note = note;
        self.glide_from = glide_from;
        self.velocity = velocity;
        self.envelope = 0.0;
        self.age = 0;
        self.count = 0;
        self.last = [0.0; 2];
        self.filter.reset();
        for lane in &mut self.lanes {
            *lane = Lane::REST;
            // Scattered phases keep 48 partials from piling up into one spike.
            for (re, im) in lane.re.iter_mut().zip(&mut lane.im) {
                (*im, *re) = (TAU * rng.unit()).sin_cos();
            }
        }
        for walk in self.detune.iter_mut().chain(&mut self.scatter) {
            *walk = [rng.bipolar(), rng.bipolar()];
        }
    }

    fn release(&mut self) {
        self.held = false;
        self.sustained = false;
        self.stage = Stage::Release;
    }

    /// Set where every partial goes during the next tick, and add this voice's noise to
    /// the shared bands.
    fn control(
        &mut self,
        tick: &Tick,
        corners: &[Corner],
        rng: &mut Rng,
        band_power: &mut [f32; NOISE_BANDS],
    ) {
        if !self.active {
            return;
        }
        if self.ending {
            // The last tick faded every partial to zero.
            self.active = false;
            self.count = 0;
            return;
        }
        let seconds = self.age as f32 / RATE;
        match self.stage {
            Stage::Attack => {
                self.envelope += (1.25 - self.envelope) * tick.attack;
                if self.envelope >= 1.0 {
                    self.envelope = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => self.envelope += (tick.sustain - self.envelope) * tick.decay,
            Stage::Release => {
                self.envelope -= self.envelope * tick.release;
                if self.envelope < 1e-4 {
                    self.envelope = 0.0;
                    self.ending = true;
                }
            }
        }

        let glide = if tick.glide_s > 0.0 {
            self.glide_from * f64::from((1.0 - seconds / tick.glide_s).max(0.0))
        } else {
            0.0
        };
        let (bend, amplitude, bow) = self.contour.eval(self.age);
        let formant_inv = tick.formant_inv * (1. + 0.30 * bow);
        let hz = 440.0
            * 2f64.powf((self.note + glide + tick.bend + f64::from(bend) * 0.01 - 69.0) / 12.0);
        let turn = (hz / f64::from(RATE)) as f32;

        // The grafted attack owns the start of the note and hands over to the morph.
        let early = (seconds / tick.graft_s).clamp(0.0, 1.0);
        let graft = tick.graft * (1.0 - early * early * (3.0 - 2.0 * early));
        let weights: [f32; 4] =
            std::array::from_fn(|c| lerp(tick.weights[c], tick.attack_weights[c], graft));
        let mut hybrid_voice = hybrid(corners, &weights, seconds, formant_inv);
        if tick.faces > 0 {
            let donor = hybrid(corners, &tick.envelope_weights, seconds, formant_inv);
            let band_of = tick.ratio.map(|ratio| {
                crate::neural_latent::face_band_position(hz as f32 * ratio, tick.faces).round()
                    as usize
            });
            let mut carrier_power = [0.0_f32; 64];
            let mut donor_power = [0.0_f32; 64];
            for (k, band) in band_of.into_iter().enumerate() {
                carrier_power[band] += hybrid_voice.amps[k].powi(2);
                donor_power[band] += donor.amps[k].powi(2);
            }
            for (amp, band) in hybrid_voice.amps.iter_mut().zip(band_of) {
                let ratio = ((donor_power[band] + 0.0001) / (carrier_power[band] + 0.0001))
                    .sqrt()
                    .clamp(0.25, 2.0);
                *amp *= lerp(1.0, ratio, 0.3);
            }
            hybrid_voice.level = lerp(hybrid_voice.level, donor.level, 0.23);
            for (noise, donor) in hybrid_voice.noise.iter_mut().zip(donor.noise) {
                *noise = lerp(*noise, donor, 0.15);
            }
        }
        let gain = self.envelope * self.velocity * amplitude;
        let scale = hybrid_voice.level * gain * VOICE_GAIN;

        let burst = if seconds < 8.0 * tick.burst_s {
            (-seconds / tick.burst_s).exp()
        } else {
            0.0
        };
        for ((power, noise), strike) in band_power
            .iter_mut()
            .zip(hybrid_voice.noise)
            .zip(tick.burst)
        {
            let amp = gain * (noise * tick.breath + strike * burst);
            *power += amp * amp;
        }

        if tick.mutate > 0.0 {
            // Now and then one partial is sent somewhere new. All of them follow slowly.
            if rng.next().is_multiple_of(8) {
                let k = rng.next() as usize % HARMONICS;
                self.detune[k][1] = rng.bipolar();
                self.scatter[k][1] = rng.bipolar();
            }
            for [now, goal] in self.detune.iter_mut().chain(&mut self.scatter) {
                *now += (*goal - *now) * MUTATE_FOLLOW;
            }
        }

        self.count = 0;
        for k in 0..HARMONICS {
            let lane = &mut self.lanes[k / LANE];
            let i = k % LANE;
            let side = if k % 2 == 0 { -1.0 } else { 1.0 };
            // The fundamental stays in the middle, higher partials lean further out.
            let mut pan = side * 0.7 * (1.0 - 1.0 / (k + 1) as f32) * tick.spread;
            let mut turn = turn * tick.ratio[k];
            if tick.mutate > 0.0 {
                turn *= 1.0 + self.detune[k][0] * tick.mutate * DETUNE;
                pan += self.scatter[k][0] * tick.mutate * 0.8;
            }
            let pan = pan.clamp(-1.0, 1.0);
            // Partials fade out between 0.40 and 0.45 of the sample rate.
            let guard = ((0.45 - turn) * 20.0).clamp(0.0, 1.0);
            let amp = hybrid_voice.amps[k] * scale * guard;
            let amp = if amp < 1e-6 { 0.0 } else { amp };
            for (now, step, goal) in [
                (
                    &mut lane.left[i],
                    &mut lane.left_step[i],
                    amp * (1.0 - pan).sqrt(),
                ),
                (
                    &mut lane.right[i],
                    &mut lane.right_step[i],
                    amp * (1.0 + pan).sqrt(),
                ),
            ] {
                if now.abs() < 1e-6 {
                    *now = 0.0;
                }
                *step = (goal - *now) / CONTROL as f32;
            }
            if amp > 0.0 || lane.left[i] != 0.0 || lane.right[i] != 0.0 {
                self.count = k + 1;
                (lane.sin[i], lane.cos[i]) = (TAU * turn).sin_cos();
                // Rounding lets the vector grow or shrink a little: pull it back to one.
                let fix = 0.5 * (3.0 - lane.re[i] * lane.re[i] - lane.im[i] * lane.im[i]);
                lane.re[i] *= fix;
                lane.im[i] *= fix;
            }
        }
    }

    // One index runs over eight arrays at once, which is what lets this loop vectorize.
    #[allow(clippy::needless_range_loop)]
    fn render(&mut self, cutoff: f64, q: f64) -> Frame {
        let mut frame = [0.0; 2];
        if self.active {
            let mut sum = [[0.0f32; LANE]; 2];
            for lane in &mut self.lanes[..self.count.div_ceil(LANE)] {
                for i in 0..LANE {
                    let re = lane.re[i] * lane.cos[i] - lane.im[i] * lane.sin[i];
                    let im = lane.re[i] * lane.sin[i] + lane.im[i] * lane.cos[i];
                    lane.re[i] = re;
                    lane.im[i] = im;
                    lane.left[i] += lane.left_step[i];
                    lane.right[i] += lane.right_step[i];
                    sum[0][i] += im * lane.left[i];
                    sum[1][i] += im * lane.right[i];
                }
            }
            let dry = sum.map(|side| side.iter().sum());
            frame = self.filter.filter(dry, cutoff, q, 0);
            self.last = frame;
            self.age += 1;
        }
        if self.cut_left > 0 {
            let gain = fade(self.cut_left as f64, TRANSITION as f64);
            frame[0] += self.cut[0] * gain;
            frame[1] += self.cut[1] * gain;
            self.cut_left -= 1;
        }
        frame
    }
}

/// One stereo noise source through 16 fixed bandpass filters, shared by all voices. Noise
/// from several voices is still just noise, so the voices only add up how much each band
/// should carry.
struct NoiseBank {
    /// Per band: the filter's `g`, its `1 / (1 + g * (g + k))`, and the gain that makes
    /// white noise come out of it at a level of one.
    g: [f32; NOISE_BANDS],
    a: [f32; NOISE_BANDS],
    unity: [f32; NOISE_BANDS],
    /// The two integrators of every band, per channel.
    first: [[f32; NOISE_BANDS]; 2],
    second: [[f32; NOISE_BANDS]; 2],
    tone: Svf,
    gain: [f32; NOISE_BANDS],
    step: [f32; NOISE_BANDS],
    /// How far each band leans to either channel.
    side: [[f32; NOISE_BANDS]; 2],
    /// How much the right channel shares the left noise, and how much it has of its own.
    width: [f32; 2],
    awake: bool,
}

impl NoiseBank {
    fn new() -> Self {
        let k = 1.0 / NOISE_Q;
        let g: [f64; NOISE_BANDS] = std::array::from_fn(|band| {
            (std::f64::consts::PI * f64::from(noise_band_hz(band) / RATE)).tan()
        });
        // The power a band lets through of white noise, summed over its real response.
        let unity = g.map(|g| {
            const STEPS: usize = 16_384;
            let passed = (0..STEPS)
                .map(|i| {
                    let angle = std::f64::consts::FRAC_PI_2 * (i as f64 + 0.5) / STEPS as f64;
                    let x = angle.tan() / g;
                    x * x / ((1.0 - x * x).powi(2) + k * k * x * x)
                })
                .sum::<f64>()
                / STEPS as f64;
            passed.sqrt().recip() as f32
        });
        Self {
            g: g.map(|g| g as f32),
            a: g.map(|g| (1.0 / (1.0 + g * (g + k))) as f32),
            unity,
            first: [[0.0; NOISE_BANDS]; 2],
            second: [[0.0; NOISE_BANDS]; 2],
            tone: Svf::default(),
            gain: [0.0; NOISE_BANDS],
            step: [0.0; NOISE_BANDS],
            side: [[1.0; NOISE_BANDS]; 2],
            width: [1.0, 0.0],
            awake: false,
        }
    }

    /// Head for the summed noise of all voices over the next tick.
    fn aim(&mut self, band_power: &[f32; NOISE_BANDS], spread: f32) {
        let was_awake = self.awake;
        self.awake = false;
        for (band, power) in band_power.iter().enumerate() {
            if self.gain[band].abs() < 1e-7 {
                self.gain[band] = 0.0;
            }
            let goal = power.sqrt() * VOICE_GAIN * FRAC_1_SQRT_2 * self.unity[band];
            let goal = if goal < 1e-7 { 0.0 } else { goal };
            self.step[band] = (goal - self.gain[band]) / CONTROL as f32;
            self.awake |= goal != 0.0 || self.gain[band] != 0.0;
            let lean = if band % 2 == 0 { 0.3 } else { -0.3 } * spread;
            self.side[0][band] = 1.0 - lean;
            self.side[1][band] = 1.0 + lean;
        }
        (self.width[1], self.width[0]) = (FRAC_PI_2 * spread).sin_cos();
        if was_awake && !self.awake {
            self.first = [[0.0; NOISE_BANDS]; 2];
            self.second = [[0.0; NOISE_BANDS]; 2];
            self.tone.reset();
        }
    }

    fn render(&mut self, rng: &mut Rng, cutoff: f64, q: f64) -> Frame {
        if !self.awake {
            return [0.0; 2];
        }
        for (gain, step) in self.gain.iter_mut().zip(self.step) {
            *gain += step;
        }
        // Uniform noise scaled to a power of one.
        let (a, b) = (rng.bipolar() * 1.732_050_8, rng.bipolar() * 1.732_050_8);
        let source = [a, a * self.width[0] + b * self.width[1]];
        let mut sum = [0.0f32; 2];
        for side in 0..2 {
            let (first, second) = (&mut self.first[side], &mut self.second[side]);
            let mut passed = [0.0f32; NOISE_BANDS];
            // The bandpass of a state-variable filter, with its frequency fixed for good.
            for band in 0..NOISE_BANDS {
                let through =
                    self.a[band] * (first[band] + self.g[band] * (source[side] - second[band]));
                let low = second[band] + self.g[band] * through;
                first[band] = crate::dsp::zap(2.0 * through - first[band]);
                second[band] = crate::dsp::zap(2.0 * low - second[band]);
                passed[band] = through * self.gain[band] * self.side[side][band];
            }
            sum[side] = passed.iter().sum();
        }
        self.tone.filter(sum, cutoff, q, 0)
    }
}

const LORENZ_START: [f32; 3] = [1.0, 1.0, 20.0];

struct Orbit {
    /// Laps, wrapped every two so both closed figures stay seamless.
    phase: f64,
    /// Where the path is now, each axis in `-1.0..=1.0`.
    offset: [f32; 2],
    wander: [[f32; 2]; 3],
    wander_clock: f32,
    lorenz: [f32; 3],
}

impl Orbit {
    fn advance(&mut self, shape: OrbitShape, rate_hz: f32, rng: &mut Rng) {
        let laps = rate_hz * TICK_S;
        self.phase = (self.phase + f64::from(laps)) % 2.0;
        let angle = (self.phase * std::f64::consts::TAU) as f32;
        self.offset = match shape {
            OrbitShape::Off => [0.0; 2],
            OrbitShape::Lissajous => [angle.sin(), (1.5 * angle + FRAC_PI_4).sin()],
            OrbitShape::Figure8 => [angle.sin(), (2.0 * angle).sin()],
            OrbitShape::Drift => {
                self.wander_clock += laps;
                if self.wander_clock >= 1.0 {
                    self.wander_clock -= 1.0;
                    self.wander[0] = [rng.bipolar(), rng.bipolar()];
                }
                let follow = (4.0 * laps).min(1.0);
                let [goal, chase, place] = &mut self.wander;
                std::array::from_fn(|axis| {
                    chase[axis] += (goal[axis] - chase[axis]) * follow;
                    place[axis] += (chase[axis] - place[axis]) * follow;
                    (1.3 * place[axis]).clamp(-1.0, 1.0)
                })
            }
            OrbitShape::Chaos => {
                let [x, y, z] = self.lorenz;
                let h = laps.min(0.01);
                let next = [
                    x + h * 10.0 * (y - x),
                    y + h * (x * (28.0 - z) - y),
                    z + h * (x * y - 8.0 / 3.0 * z),
                ];
                self.lorenz = if next.iter().all(|v| v.is_finite() && v.abs() < 200.0) {
                    next
                } else {
                    LORENZ_START
                };
                [
                    (self.lorenz[0] / 20.0).clamp(-1.0, 1.0),
                    ((self.lorenz[2] - 25.0) / 22.0).clamp(-1.0, 1.0),
                ]
            }
        };
    }
}

/// A 16-voice instrument that plays the timbre between four [`TimbreDna`] corners.
pub struct ChimeraEngine {
    corners: Vec<Corner>,
    voices: Vec<Voice>,
    noise: NoiseBank,
    rng: Rng,
    orbit: Orbit,
    bend: Ramp,
    pedal: bool,
    last_note: Option<f64>,
    tick: u32,
    /// Smoothed x, y, body warp, formant shift, breath, cutoff and resonance.
    smooth: Option<[f32; 7]>,
    ratio: [f32; HARMONICS],
    ratio_of: [f32; 2],
    cutoff: f64,
    q: f64,
}

impl Default for ChimeraEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ChimeraEngine {
    pub(crate) fn clear(&mut self) {
        self.voices.fill_with(Voice::idle);
        self.noise.first.fill([0.0; NOISE_BANDS]);
        self.noise.second.fill([0.0; NOISE_BANDS]);
        self.noise.tone = Svf::default();
        self.noise.gain.fill(0.0);
        self.noise.step.fill(0.0);
        self.noise.awake = false;
        self.bend = Ramp::new(0.0);
        self.pedal = false;
        self.last_note = None;
    }

    /// An engine with Bowed Glass, Throat Choir, Plucked Membrane and Vapor Brass on
    /// corners A to D.
    pub fn new() -> Self {
        Self::with_corners(
            [
                Archetype::BowedGlass,
                Archetype::ThroatChoir,
                Archetype::PluckedMembrane,
                Archetype::VaporBrass,
            ]
            .map(|archetype| Arc::new(TimbreDna::archetype(archetype))),
        )
    }

    /// Corners in the order A (top left), B (top right), C (bottom left), D (bottom right).
    pub fn with_corners(corners: [Arc<TimbreDna>; 4]) -> Self {
        Self {
            corners: corners.into_iter().map(Corner::new).collect(),
            voices: vec![Voice::idle(); VOICES],
            noise: NoiseBank::new(),
            rng: Rng(0x9e37_79b9),
            orbit: Orbit {
                phase: 0.0,
                offset: [0.0; 2],
                wander: [[0.0; 2]; 3],
                wander_clock: 1.0,
                lorenz: LORENZ_START,
            },
            bend: Ramp::new(0.0),
            pedal: false,
            last_note: None,
            tick: 0,
            smooth: None,
            ratio: std::array::from_fn(|k| (k + 1) as f32),
            ratio_of: [1.0, 0.0],
            cutoff: 16_000.0,
            q: std::f64::consts::FRAC_1_SQRT_2,
        }
    }

    /// Put a sound on corner 0 to 3 (A to D). Sounding notes move over to it within a tick.
    ///
    /// # Panics
    /// When `corner` is 4 or more.
    pub fn set_corner(&mut self, corner: usize, dna: Arc<TimbreDna>) {
        self.corners[corner] = Corner::new(dna);
    }

    /// The sound on corner 0 to 3 (A to D).
    ///
    /// # Panics
    /// When `corner` is 4 or more.
    pub fn corner(&self, corner: usize) -> &Arc<TimbreDna> {
        &self.corners[corner].dna
    }

    /// Start a note `cents` away from MIDI `pitch`. A velocity of zero releases it.
    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        self.note_on_ornament(pitch, cents, velocity, Default::default());
    }

    pub(crate) fn note_on_ornament(
        &mut self,
        pitch: u8,
        cents: f32,
        velocity: f32,
        contour: crate::samaveda::OrnamentGate,
    ) {
        let velocity = clean(velocity);
        if velocity == 0.0 {
            return self.note_off(pitch);
        }
        let note = f64::from(pitch) + 0.01 * f64::from(bounded(cents, -1200.0, 1200.0, 0.0));
        // The same key struck again lets its earlier note ring out.
        for voice in &mut self.voices {
            if voice.active && voice.pitch == pitch && (voice.held || voice.sustained) {
                voice.release();
            }
        }
        let oldest = |voices: &[Voice], releasing: bool| {
            voices
                .iter()
                .enumerate()
                .filter(|(_, voice)| !releasing || voice.stage == Stage::Release)
                .max_by_key(|(_, voice)| voice.age)
                .map(|(index, _)| index)
        };
        let index = self
            .voices
            .iter()
            .position(|voice| !voice.active)
            .or_else(|| oldest(&self.voices, true))
            .or_else(|| oldest(&self.voices, false))
            .unwrap_or(0);
        let glide_from = self.last_note.map_or(0.0, |last| last - note);
        self.last_note = Some(note);
        self.voices[index].contour = contour;
        self.voices[index].start(pitch, note, glide_from, velocity, &mut self.rng);
    }

    /// Release the notes on `pitch`, or leave them to the pedal when it is down.
    pub fn note_off(&mut self, pitch: u8) {
        for voice in &mut self.voices {
            if voice.active && voice.held && voice.pitch == pitch {
                if self.pedal {
                    voice.held = false;
                    voice.sustained = true;
                } else {
                    voice.release();
                }
            }
        }
    }

    /// The sustain pedal: while down, released keys keep sounding.
    pub fn set_sustain(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            for voice in &mut self.voices {
                if voice.active && voice.sustained {
                    voice.release();
                }
            }
        }
    }

    pub fn set_pitch_bend(&mut self, semitones: f64) {
        if semitones.is_finite() {
            self.bend.set(semitones.clamp(-48.0, 48.0), true);
        }
    }

    /// Release every note, whatever the pedal says.
    pub fn all_notes_off(&mut self) {
        self.pedal = false;
        for voice in &mut self.voices {
            if voice.active {
                voice.release();
            }
        }
    }

    /// Whether anything is still audible.
    pub fn sounding(&self) -> bool {
        self.noise.awake
            || self
                .voices
                .iter()
                .any(|voice| voice.active || voice.cut_left > 0)
    }

    /// The next stereo sample at 48 kHz.
    pub fn render_frame(&mut self, params: &ChimeraParams) -> Frame {
        if self.tick == 0 {
            self.control(params);
        }
        self.tick = (self.tick + 1) % CONTROL;
        self.bend.next();
        let mut frame = self.noise.render(&mut self.rng, self.cutoff, self.q);
        for voice in &mut self.voices {
            if voice.active || voice.cut_left > 0 {
                let voiced = voice.render(self.cutoff, self.q);
                frame[0] += voiced[0];
                frame[1] += voiced[1];
            }
        }
        frame
    }

    /// Actual smoothed, tide-modulated point consumed by the hybridizer.
    pub(crate) fn sounding_xy(&self, params: &ChimeraParams) -> (f32, f32) {
        self.smooth
            .map_or_else(|| self.active_xy(params), |s| (s[0], s[1]))
    }

    /// Where the morph point is right now, orbit included. For drawing the XY pad.
    pub fn active_xy(&self, params: &ChimeraParams) -> (f32, f32) {
        let depth = match params.orbit_shape {
            OrbitShape::Off => 0.0,
            _ => 0.5 * clean(params.orbit_depth),
        };
        let at = |center: f32, offset: f32| {
            (bounded(center, 0.0, 1.0, 0.5) + offset * depth).clamp(0.0, 1.0)
        };
        (
            at(params.morph_x, self.orbit.offset[0]),
            at(params.morph_y, self.orbit.offset[1]),
        )
    }

    /// The harmonic profile of the hybrid at the morph point, loudest band at 1.0. Bands 0
    /// to 15 are harmonics 1 to 16, bands 16 to 31 each join two of harmonics 17 to 48. It
    /// follows the newest held note through its attack and shows the sustained body when
    /// no key is down.
    pub fn preview_spectrum(&self, params: &ChimeraParams) -> [f32; 32] {
        let seconds = self
            .voices
            .iter()
            .filter(|voice| voice.active && voice.stage != Stage::Release)
            .map(|voice| voice.age)
            .min()
            .map_or(DNA_SECONDS, |age| age as f32 / RATE);
        self.preview_spectrum_at(params, seconds)
    }

    /// The harmonic profile `seconds` into a note, for a display that plays no notes.
    pub fn preview_spectrum_at(&self, params: &ChimeraParams, seconds: f32) -> [f32; 32] {
        let (x, y) = self.active_xy(params);
        let formant = bounded(params.formant_shift, -24.0, 24.0, 0.0);
        let amps = hybrid(
            &self.corners,
            &corner_weights(x, y),
            seconds,
            2f32.powf(-formant / 12.0),
        )
        .amps;
        let mut bands: [f32; 32] = std::array::from_fn(|band| {
            if band < 16 {
                amps[band]
            } else {
                let k = 16 + 2 * (band - 16);
                amps[k].hypot(amps[k + 1])
            }
        });
        let top = bands.iter().fold(0.0f32, |top, x| top.max(*x));
        if top > 0.0 {
            bands.iter_mut().for_each(|band| *band /= top);
        }
        bands
    }

    /// Once per tick: move the orbit, smooth the knobs and give every voice its next goal.
    fn control(&mut self, params: &ChimeraParams) {
        let rate = bounded(params.orbit_rate_hz, 0.0, 8.0, 0.0);
        self.orbit.advance(params.orbit_shape, rate, &mut self.rng);
        let (x, y) = self.active_xy(params);
        let goals = [
            x,
            y,
            bounded(params.body_warp, -1.0, 1.0, 0.0),
            bounded(params.formant_shift, -24.0, 24.0, 0.0),
            clean(params.breath),
            bounded(params.cutoff_hz, 80.0, 20_000.0, 16_000.0),
            bounded(params.resonance, 0.5, 8.0, FRAC_1_SQRT_2),
        ];
        let mut smooth = self.smooth.unwrap_or(goals);
        for (now, goal) in smooth.iter_mut().zip(goals) {
            *now += (goal - *now) * SMOOTH;
        }
        self.smooth = Some(smooth);
        let [x, y, warp, formant, breath, cutoff, resonance] = smooth;
        self.cutoff = f64::from(cutoff);
        self.q = f64::from(resonance);

        let weights = corner_weights(x, y);
        let attack_weights = match params.attack_corner {
            AttackCorner::Morph => weights,
            AttackCorner::A => [1.0, 0.0, 0.0, 0.0],
            AttackCorner::B => [0.0, 1.0, 0.0, 0.0],
            AttackCorner::C => [0.0, 0.0, 1.0, 0.0],
            AttackCorner::D => [0.0, 0.0, 0.0, 1.0],
        };
        let graft = clean(params.attack_graft);
        let mut burst = [0.0f32; NOISE_BANDS];
        let (mut burst_s, mut stiffness) = (0.0, 0.0);
        for (c, corner) in self.corners.iter().enumerate() {
            let weight = lerp(weights[c], attack_weights[c], graft);
            for (sum, amp) in burst.iter_mut().zip(corner.burst) {
                *sum += weight * amp;
            }
            burst_s += weight * corner.decay_s;
            stiffness += weights[c] * corner.inharmonicity;
        }

        let power = 1.0 + 0.42 * warp;
        if self.ratio_of != [power, stiffness] {
            self.ratio_of = [power, stiffness];
            for (k, ratio) in self.ratio.iter_mut().enumerate() {
                let k = (k + 1) as f32;
                *ratio = k.powf(power) * (1.0 + stiffness * (k * k - 1.0)).sqrt();
            }
        }

        // An envelope stage covers its time when it closes this share of the gap per tick.
        let pace = |ms: f32, max: f32, spans: f32| {
            let ms = bounded(ms, 0.0, max, 0.0);
            if ms <= 0.0 {
                1.0
            } else {
                1.0 - (-TICK_S * 1000.0 * spans / ms).exp()
            }
        };
        let tick = Tick {
            weights,
            envelope_weights: corner_weights(0.0, y),
            faces: params.faces.min(64),
            attack_weights,
            graft,
            graft_s: (4.0 * burst_s).max(0.02),
            burst,
            burst_s,
            ratio: self.ratio,
            formant_inv: 2f32.powf(-formant / 12.0),
            breath: breath / 0.35,
            mutate: clean(params.mutate),
            spread: clean(params.stereo_spread),
            attack: pace(params.attack_ms, 5000.0, 1.609),
            decay: pace(params.decay_ms, 10_000.0, 4.6),
            sustain: clean(params.sustain),
            release: pace(params.release_ms, 10_000.0, 6.9),
            glide_s: bounded(params.glide_ms, 0.0, 1000.0, 0.0) * 0.001,
            bend: self.bend.value(),
        };
        let mut band_power = [0.0f32; NOISE_BANDS];
        for voice in &mut self.voices {
            voice.control(&tick, &self.corners, &mut self.rng, &mut band_power);
        }
        self.noise.aim(&band_power, tick.spread);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A3: u8 = 57;
    const SECOND: usize = crate::SAMPLE_RATE as usize;

    fn engine_of(corners: [Archetype; 4]) -> ChimeraEngine {
        ChimeraEngine::with_corners(corners.map(|a| Arc::new(TimbreDna::archetype(a))))
    }

    fn render(engine: &mut ChimeraEngine, params: &ChimeraParams, frames: usize) -> Vec<Frame> {
        (0..frames).map(|_| engine.render_frame(params)).collect()
    }

    fn mono(frames: &[Frame]) -> Vec<f32> {
        frames.iter().map(|f| 0.5 * (f[0] + f[1])).collect()
    }

    fn rms(signal: &[f32]) -> f32 {
        (signal.iter().map(|x| x * x).sum::<f32>() / signal.len().max(1) as f32).sqrt()
    }

    fn all_finite(frames: &[Frame]) -> bool {
        frames.iter().flatten().all(|x| x.is_finite())
    }

    fn largest_step(frames: &[Frame]) -> f32 {
        frames
            .windows(2)
            .map(|pair| {
                (pair[1][0] - pair[0][0])
                    .abs()
                    .max((pair[1][1] - pair[0][1]).abs())
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn faces_borrow_the_left_envelope_without_replacing_the_carrier() {
        let corners = [
            Archetype::PluckedMembrane,
            Archetype::ThroatChoir,
            Archetype::PluckedMembrane,
            Archetype::ThroatChoir,
        ];
        let play = |faces| {
            let mut engine = engine_of(corners);
            engine.note_on(57, 0.0, 0.8);
            render(
                &mut engine,
                &ChimeraParams {
                    morph_x: 1.0,
                    faces,
                    ..ChimeraParams::default()
                },
                12_000,
            )
        };
        let plain = mono(&play(0));
        let two = mono(&play(2));
        let eight = mono(&play(8));
        assert!(distance(&plain, &eight) > 0.002);
        assert!(distance(&two, &eight) > 0.002);
        assert!(rms(&eight) > 0.5 * rms(&plain));
    }

    const SPECTRUM: usize = 16_384;
    const BIN_HZ: f32 = RATE / SPECTRUM as f32;

    /// Magnitudes of the first 16384 samples under a Hann window.
    fn spectrum(signal: &[f32]) -> Vec<f32> {
        let window = hann(SPECTRUM.min(signal.len()));
        let mut bins: Vec<Complex32> = signal
            .iter()
            .zip(&window)
            .map(|(x, w)| Complex32::new(x * w, 0.0))
            .collect();
        bins.resize(SPECTRUM, Complex32::new(0.0, 0.0));
        FftPlanner::new()
            .plan_fft_forward(SPECTRUM)
            .process(&mut bins);
        bins[..SPECTRUM / 2].iter().map(|bin| bin.norm()).collect()
    }

    fn centroid(magnitudes: &[f32]) -> f32 {
        let energy = |bin: usize| magnitudes[bin] * magnitudes[bin];
        let total: f32 = (1..magnitudes.len()).map(energy).sum();
        (1..magnitudes.len())
            .map(|bin| energy(bin) * bin as f32 * BIN_HZ)
            .sum::<f32>()
            / total
    }

    /// Frequency and magnitude of the strongest partial within `span` hertz of `near`.
    fn partial(magnitudes: &[f32], near: f32, span: f32) -> (f32, f32) {
        let range = ((near - span) / BIN_HZ) as usize..=((near + span) / BIN_HZ) as usize;
        let top = range
            .max_by(|&a, &b| magnitudes[a].total_cmp(&magnitudes[b]))
            .unwrap();
        let log = |bin: usize| (magnitudes[bin] + 1e-12).ln();
        let bend = log(top - 1) - 2.0 * log(top) + log(top + 1);
        let shift = if bend < 0.0 {
            0.5 * (log(top - 1) - log(top + 1)) / bend
        } else {
            0.0
        };
        ((top as f32 + shift) * BIN_HZ, magnitudes[top])
    }

    /// Energy per third of an octave from 100 Hz, as a unit vector: the timbre without
    /// the level.
    fn profile(magnitudes: &[f32]) -> Vec<f32> {
        let mut bands = [0.0f32; 24];
        for (bin, magnitude) in magnitudes.iter().enumerate().skip(1) {
            let band = (3.0 * (bin as f32 * BIN_HZ / 100.0).log2()).floor();
            if (0.0..24.0).contains(&band) {
                bands[band as usize] += magnitude * magnitude;
            }
        }
        let norm = bands.iter().map(|x| x * x).sum::<f32>().sqrt();
        bands.iter().map(|x| x / norm).collect()
    }

    fn distance(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt()
    }

    /// A DNA of nothing but the fundamental.
    fn sine(amplitude: f32) -> TimbreDna {
        let mut dna = TimbreDna::silent("sine");
        for frame in &mut dna.harmonic_env {
            frame[0] = amplitude;
        }
        dna
    }

    #[test]
    fn harmonic_and_noise_levels_mean_what_the_dna_says() {
        let params = ChimeraParams {
            stereo_spread: 0.0,
            cutoff_hz: 20_000.0,
            ..ChimeraParams::default()
        };
        let level = |dna: TimbreDna, params: &ChimeraParams| {
            let mut engine = ChimeraEngine::with_corners([(); 4].map(|_| Arc::new(dna.clone())));
            engine.note_on(A3, 0.0, 1.0);
            let audio = render(&mut engine, params, 3 * SECOND);
            assert_eq!(audio.iter().find(|frame| frame[0] != frame[1]), None);
            rms(&mono(&audio[SECOND..]))
        };
        // A harmonic at 0.8 is a sine of 0.8 times the voice gain.
        let sine_level = 0.8 * VOICE_GAIN * FRAC_1_SQRT_2;
        let tone = level(sine(0.8), &params);
        assert!((tone / sine_level - 1.0).abs() < 0.01, "sine at {tone}");
        // A noise band at 0.8 carries the power of that sine, wherever the band lies.
        for band in [6, 10, 13] {
            let mut dna = TimbreDna::silent("band");
            for frame in &mut dna.noise_env {
                frame[band] = 0.8;
            }
            let noise = level(dna.clone(), &params);
            assert!(
                (noise / sine_level - 1.0).abs() < 0.08,
                "band {band} at {noise} for {sine_level}"
            );
            // Breath scales it, from nothing to nearly three times as much.
            let breathless = ChimeraParams {
                breath: 0.0,
                ..params
            };
            assert_eq!(level(dna.clone(), &breathless), 0.0);
            let windy = ChimeraParams {
                breath: 0.7,
                ..params
            };
            assert!((level(dna, &windy) / noise - 2.0).abs() < 0.2);
        }
    }

    #[test]
    fn all_archetypes_produce_distinct_musical_spectra() {
        let params = ChimeraParams::default();
        let mut sounds = Vec::new();
        for archetype in Archetype::ALL {
            let dna = TimbreDna::archetype(archetype);
            let values = dna.harmonic_env.iter().flatten();
            assert!(
                values
                    .chain(dna.noise_env.iter().flatten())
                    .chain(&dna.attack_burst)
                    .all(|x| (0.0..=1.0).contains(x)),
                "{} leaves 0..=1",
                dna.name
            );
            assert!((5.0..=180.0).contains(&dna.attack_decay_ms));
            assert!((0.0..=1.0).contains(&dna.brightness));

            let mut engine = engine_of([archetype; 4]);
            engine.note_on(A3, 0.0, 0.9);
            let audio = render(&mut engine, &params, SECOND);
            assert!(all_finite(&audio), "{} is not finite", dna.name);
            let peak = audio
                .iter()
                .flatten()
                .fold(0.0f32, |top, x| top.max(x.abs()));
            assert!(peak < 1.0, "{} clips at {peak}", dna.name);
            let body = mono(&audio[SECOND / 20..]);
            assert!(rms(&body) > 0.004, "{} is silent: {}", dna.name, rms(&body));
            let magnitudes = spectrum(&body);
            let (hz, _) = partial(&magnitudes, 220.0, 30.0);
            assert!((hz - 220.0).abs() < 0.5, "{} plays A3 at {hz} Hz", dna.name);
            sounds.push((
                dna.name,
                centroid(&magnitudes),
                profile(&magnitudes),
                dna.brightness,
            ));
        }
        // Some of the new materials share a spectral centroid but change differently
        // over the note. The register test compares the full signal for every pair.
        let original = &sounds[..=Archetype::WoodContact as usize];
        for (i, a) in original.iter().enumerate() {
            for b in &original[i + 1..] {
                assert!(
                    (a.1 / b.1).ln().abs() > 0.02,
                    "{} and {} share a centroid: {} and {} Hz",
                    a.0,
                    b.0,
                    a.1,
                    b.1
                );
                let apart = distance(&a.2, &b.2);
                assert!(apart > 0.1, "{} and {} sound alike: {apart}", a.0, b.0);
                assert!(
                    (a.3 - b.3).abs() > 1e-3,
                    "{} and {} are as bright",
                    a.0,
                    b.0
                );
            }
        }
    }

    #[test]
    fn all_twenty_four_archetypes_sound_distinct_across_registers() {
        assert_eq!(Archetype::ALL.len(), 24);
        for pitch in [36, 57, 81] {
            let mut sounds: Vec<(Archetype, Vec<f32>)> = Vec::new();
            for archetype in Archetype::ALL {
                assert_eq!(Archetype::from_key(archetype.key()), Some(archetype));
                let dna = archetype.dna();
                let mut engine = ChimeraEngine::with_corners([(); 4].map(|_| dna.clone()));
                engine.note_on(pitch, 0.0, 0.9);
                let audio = render(&mut engine, &ChimeraParams::default(), SECOND);
                assert!(all_finite(&audio), "{archetype:?} is not finite at {pitch}");
                let mut signal = mono(&audio);
                let level = rms(&signal);
                assert!(level > 0.004, "{archetype:?} is silent at {pitch}: {level}");
                // Compare shape independently of loudness.
                signal.iter_mut().for_each(|sample| *sample /= level);
                for (other, previous) in &sounds {
                    let apart = distance(&signal, previous) / (signal.len() as f32).sqrt();
                    assert!(
                        apart > 0.1,
                        "{archetype:?} and {other:?} at {pitch}: {apart}"
                    );
                }
                sounds.push((archetype, signal));
            }
        }
    }

    #[test]
    fn xy_morph_interpolates_timbre_smoothly_across_four_corners() {
        let mut engine = engine_of([
            Archetype::SubOrgan,
            Archetype::ThroatChoir,
            Archetype::BronzeReed,
            Archetype::ElectricBow,
        ]);
        let mut params = ChimeraParams {
            morph_x: 0.0,
            morph_y: 0.0,
            ..ChimeraParams::default()
        };
        engine.note_on(A3, 0.0, 0.8);
        // Let every corner reach its sustained body before the pad moves.
        render(&mut engine, &params, 3 * SECOND);
        let still = render(&mut engine, &params, SECOND / 2);
        let sweep = 3 * SECOND;
        let mut audio = Vec::with_capacity(sweep);
        for frame in 0..sweep {
            let along = frame as f32 / sweep as f32;
            params.morph_x = along;
            params.morph_y = along;
            audio.push(engine.render_frame(&params));
        }
        params.morph_x = 1.0;
        params.morph_y = 1.0;
        let arrived = render(&mut engine, &params, SECOND / 2);
        assert!(all_finite(&audio));

        // No clicks: the wave never jumps further than it does while the pad is at rest.
        let calm = largest_step(&still).max(largest_step(&arrived));
        assert!(
            largest_step(&audio) < 1.5 * calm,
            "the sweep jumps {} against {calm} at rest",
            largest_step(&audio)
        );

        // No hole in the middle: the level stays between that of the two ends.
        let levels: Vec<f32> = mono(&audio).chunks(4096).map(rms).collect();
        let (low, high) = levels.iter().fold((f32::MAX, 0.0f32), |(low, high), x| {
            (low.min(*x), high.max(*x))
        });
        let ends = [rms(&mono(&still)), rms(&mono(&arrived))];
        assert!(
            low > 0.7 * ends[0].min(ends[1]),
            "level collapses to {low}, ends at {ends:?}"
        );
        assert!(
            high < 1.4 * ends[0].max(ends[1]),
            "level swells to {high}, ends at {ends:?}"
        );

        // The timbre travels the whole way in small steps.
        let timbres: Vec<Vec<f32>> = mono(&audio)
            .as_chunks::<SPECTRUM>()
            .0
            .iter()
            .map(|chunk| profile(&spectrum(chunk)))
            .collect();
        let whole = distance(&timbres[0], timbres.last().unwrap());
        assert!(whole > 0.3, "the corners sound alike: {whole}");
        for pair in timbres.windows(2) {
            let step = distance(&pair[0], &pair[1]);
            assert!(
                step < 0.5 * whole,
                "a step of {step} in a journey of {whole}"
            );
        }
        let middle = &timbres[timbres.len() / 2];
        assert!(distance(&timbres[0], middle) < whole);
        assert!(distance(middle, timbres.last().unwrap()) < whole);

        // Not a crossfade: a harmonic only one corner has is all but gone halfway, where a
        // crossfade would still play it at half strength.
        let lone = |harmonic: usize| {
            let mut dna = TimbreDna::silent("lone");
            for frame in &mut dna.harmonic_env {
                frame[0] = 0.6;
                frame[harmonic - 1] = 0.6;
            }
            Arc::new(dna)
        };
        let third = |x: f32| {
            let mut engine = ChimeraEngine::with_corners([lone(3), lone(5), lone(3), lone(5)]);
            let params = ChimeraParams {
                morph_x: x,
                ..ChimeraParams::default()
            };
            engine.note_on(A3, 0.0, 0.8);
            let audio = mono(&render(&mut engine, &params, SECOND / 2));
            let magnitudes = spectrum(&audio[2048..]);
            partial(&magnitudes, 660.0, 20.0).1 / partial(&magnitudes, 220.0, 20.0).1
        };
        assert!(
            third(0.0) > 0.8,
            "corner A lost its third harmonic: {}",
            third(0.0)
        );
        assert!(
            third(0.5) < 0.05,
            "halfway still crossfades: {}",
            third(0.5)
        );
    }

    #[test]
    fn body_warp_creates_inharmonic_overtones_and_formant_shifts_envelope() {
        let play = |archetype: Archetype, params: ChimeraParams| {
            let mut engine = engine_of([archetype; 4]);
            engine.note_on(A3, 0.0, 0.8);
            let audio = mono(&render(&mut engine, &params, 2 * SECOND));
            spectrum(&audio[SECOND..])
        };
        let plain = play(Archetype::SubOrgan, ChimeraParams::default());
        let warped = play(
            Archetype::SubOrgan,
            ChimeraParams {
                body_warp: 0.6,
                ..ChimeraParams::default()
            },
        );
        // k^(1 + 0.42 * 0.6) puts harmonics 2 and 3 at 2.382 and 3.957 times 220 Hz.
        let power = 1.0 + 0.42 * 0.6;
        for k in [2.0f32, 3.0] {
            let harmonic = 220.0 * k;
            let (hz, strength) = partial(&plain, harmonic, 12.0);
            assert!((hz - harmonic).abs() < 0.5, "harmonic {k} sits at {hz} Hz");
            let moved = 220.0 * k.powf(power);
            let (hz, there) = partial(&warped, moved, 12.0);
            assert!(
                (hz - moved).abs() < 0.5,
                "warped partial {k} sits at {hz}, not {moved}"
            );
            assert!(
                there > 0.5 * strength,
                "warped partial {k} lost its strength"
            );
        }
        let (_, left_behind) = partial(&warped, 440.0, 12.0);
        let (_, before) = partial(&plain, 440.0, 12.0);
        assert!(
            left_behind < 0.02 * before,
            "440 Hz still sounds after the warp"
        );
        let (hz, _) = partial(&warped, 220.0, 12.0);
        assert!(
            (hz - 220.0).abs() < 0.3,
            "the warp moved the fundamental to {hz}"
        );

        let throat = |formant_shift: f32| {
            play(
                Archetype::ThroatChoir,
                ChimeraParams {
                    formant_shift,
                    ..ChimeraParams::default()
                },
            )
        };
        let (small, natural, large) = (throat(12.0), throat(0.0), throat(-12.0));
        for (name, sound) in [("up", &small), ("none", &natural), ("down", &large)] {
            let (hz, _) = partial(sound, 220.0, 12.0);
            assert!(
                (hz - 220.0).abs() < 0.3,
                "formant shift {name} moved the pitch to {hz}"
            );
        }
        assert!(
            centroid(&small) > 1.3 * centroid(&natural),
            "a small throat is not brighter: {} against {}",
            centroid(&small),
            centroid(&natural)
        );
        assert!(
            centroid(&large) < 0.8 * centroid(&natural),
            "a large throat is not darker: {} against {}",
            centroid(&large),
            centroid(&natural)
        );
        // The balance between the first two harmonics follows the first formant.
        let balance = |sound: &[f32]| partial(sound, 440.0, 12.0).1 / partial(sound, 220.0, 12.0).1;
        assert!(balance(&small) < 0.6 * balance(&natural));
    }

    #[test]
    fn attack_graft_and_autonomous_orbit_modulate_held_notes() {
        let corners = [
            Archetype::ElectricBow,
            Archetype::SubOrgan,
            Archetype::IceMarimba,
            Archetype::BronzeReed,
        ];
        // Every moving shape carries the point around and stays on the pad.
        for shape in [
            OrbitShape::Lissajous,
            OrbitShape::Figure8,
            OrbitShape::Drift,
            OrbitShape::Chaos,
        ] {
            let mut engine = engine_of(corners);
            let params = ChimeraParams {
                orbit_depth: 0.8,
                orbit_rate_hz: 1.0,
                orbit_shape: shape,
                ..ChimeraParams::default()
            };
            let mut path = Vec::new();
            for _ in 0..200 {
                render(&mut engine, &params, SECOND / 50);
                path.push(engine.active_xy(&params));
            }
            assert!(
                path.iter()
                    .all(|(x, y)| (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y))
            );
            let span = |axis: fn(&(f32, f32)) -> f32| {
                let (low, high) = path
                    .iter()
                    .map(axis)
                    .fold((1.0f32, 0.0f32), |(low, high), v| (low.min(v), high.max(v)));
                high - low
            };
            assert!(
                span(|p| p.0) > 0.25,
                "{shape:?} hardly moves x: {}",
                span(|p| p.0)
            );
            assert!(
                span(|p| p.1) > 0.25,
                "{shape:?} hardly moves y: {}",
                span(|p| p.1)
            );
            let jump = path
                .windows(2)
                .map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1))
                .fold(0.0, f32::max);
            assert!(jump < 0.2, "{shape:?} jumps {jump} in 20 ms");
        }

        // A held note under the orbit keeps changing, the same note without it does not.
        let journey = |orbit_depth: f32| {
            let mut engine = engine_of(corners);
            let params = ChimeraParams {
                orbit_depth,
                orbit_rate_hz: 0.5,
                ..ChimeraParams::default()
            };
            engine.note_on(A3, 0.0, 0.8);
            render(&mut engine, &params, 3 * SECOND);
            let centre = engine.active_xy(&params);
            let audio = mono(&render(&mut engine, &params, 2 * SECOND));
            assert!(audio.iter().all(|x| x.is_finite()));
            let timbres: Vec<Vec<f32>> = audio
                .as_chunks::<SPECTRUM>()
                .0
                .iter()
                .map(|chunk| profile(&spectrum(chunk)))
                .collect();
            let travelled = timbres
                .windows(2)
                .map(|pair| distance(&pair[0], &pair[1]))
                .sum::<f32>();
            (centre, engine.active_xy(&params), travelled)
        };
        let (from, to, moving) = journey(0.8);
        let (rest_from, rest_to, resting) = journey(0.0);
        assert_ne!(from, to);
        assert_eq!(rest_from, (0.5, 0.5));
        assert_eq!(rest_to, (0.5, 0.5));
        assert!(
            moving > 0.3,
            "the orbit leaves the spectrum alone: {moving}"
        );
        assert!(
            moving > 5.0 * resting,
            "orbit {moving} against rest {resting}"
        );
        let off = ChimeraParams {
            orbit_depth: 0.8,
            orbit_shape: OrbitShape::Off,
            ..ChimeraParams::default()
        };
        let mut engine = engine_of(corners);
        render(&mut engine, &off, SECOND / 10);
        assert_eq!(engine.active_xy(&off), (0.5, 0.5));

        // The marimba's strike on the bow's body: a new attack, the same sustain.
        let graft = |attack_graft: f32| {
            let mut engine = engine_of(corners);
            let params = ChimeraParams {
                morph_x: 0.0,
                morph_y: 0.0,
                attack_graft,
                attack_corner: AttackCorner::C,
                ..ChimeraParams::default()
            };
            engine.note_on(A3, 0.0, 0.8);
            let audio = mono(&render(&mut engine, &params, 3 * SECOND));
            (rms(&audio[..SECOND / 40]), audio[2 * SECOND..].to_vec())
        };
        let (soft_attack, bowed) = graft(0.0);
        let (struck_attack, grafted) = graft(1.0);
        assert!(
            struck_attack > 3.0 * soft_attack,
            "the graft adds no strike: {struck_attack} against {soft_attack}"
        );
        assert!((rms(&grafted) / rms(&bowed) - 1.0).abs() < 0.05);
        let apart = distance(&profile(&spectrum(&bowed)), &profile(&spectrum(&grafted)));
        assert!(
            apart < 0.05,
            "the graft changed the sustained body by {apart}"
        );
    }

    #[test]
    fn audio_to_timbre_dna_round_trip() {
        // A bell with the spectrum of a saw: harmonic k at 1/k, the upper ones dying first.
        let root = 330.0f32;
        let recording: Vec<Frame> = (0..2 * SECOND)
            .map(|n| {
                let t = n as f32 / RATE;
                let wave: f32 = (1..=30)
                    .map(|k| {
                        let k = k as f32;
                        (TAU * k * root * t).sin() / k * (-t * (1.0 + 0.15 * k)).exp()
                    })
                    .sum();
                [0.4 * wave, 0.3 * wave]
            })
            .collect();
        let found = detect_root_hz(&recording).unwrap();
        assert!((found - root).abs() < 0.5, "heard {found} Hz for {root} Hz");

        let dna = TimbreDna::from_audio("saw bell", &recording, None);
        assert_eq!(dna.name, "saw bell");
        let values = dna.harmonic_env.iter().flatten();
        assert!(
            values
                .chain(dna.noise_env.iter().flatten())
                .chain(&dna.attack_burst)
                .all(|x| (0.0..=1.0).contains(x))
        );
        assert!((5.0..=180.0).contains(&dna.attack_decay_ms));
        // The loudest moment fills the scale, and it is the attack.
        let level = |frame: usize| {
            let harmonics = &dna.harmonic_env[frame];
            harmonics.iter().map(|x| x * x).sum::<f32>().sqrt()
        };
        let top = (0..DNA_FRAMES).map(level).fold(0.0, f32::max);
        assert!((0.5..=1.0).contains(&top), "peak level {top}");
        assert!(level(DNA_FRAMES - 1) < 0.3 * level(6));
        // The harmonics come back as they went in, frame by frame.
        for frame in [8, 12, 18, 24] {
            let t = TimbreDna::frame_seconds(frame);
            let harmonics = &dna.harmonic_env[frame];
            for k in [2usize, 3, 5, 9] {
                let expected = (-0.15 * (k - 1) as f32 * t).exp() / k as f32;
                let measured = harmonics[k - 1] / harmonics[0];
                assert!(
                    (measured / expected - 1.0).abs() < 0.12,
                    "frame {frame} harmonic {k}: {measured} for {expected}"
                );
            }
            let noise = dna.noise_env[frame].iter().map(|x| x * x).sum::<f32>();
            assert!(
                noise < 0.01 * level(frame).powi(2),
                "frame {frame} hears noise"
            );
        }
        assert_eq!(dna.harmonic_inharmonicity, 0.0);
        // Knowing the pitch beforehand makes no difference.
        let told = TimbreDna::from_audio("saw bell", &recording, Some(root));
        for (a, b) in dna
            .harmonic_env
            .iter()
            .flatten()
            .zip(told.harmonic_env.iter().flatten())
        {
            assert!((a - b).abs() < 0.02, "told {b}, found {a}");
        }

        let mut engine = engine_of([Archetype::SubOrgan; 4]);
        engine.set_corner(0, Arc::new(dna));
        assert_eq!(engine.corner(0).name, "saw bell");
        let params = ChimeraParams {
            morph_x: 0.0,
            morph_y: 0.0,
            ..ChimeraParams::default()
        };
        engine.note_on(A3, 0.0, 0.9);
        let audio = render(&mut engine, &params, 2 * SECOND);
        assert!(all_finite(&audio));
        for side in 0..2 {
            let channel: Vec<f32> = audio.iter().map(|frame| frame[side]).collect();
            assert!(
                rms(&channel[..SECOND / 2]) > 0.01,
                "channel {side} is silent"
            );
        }
        assert!(
            audio.iter().any(|frame| frame[0] != frame[1]),
            "the sound is mono"
        );
        let sound = mono(&audio);
        let magnitudes = spectrum(&sound[SECOND / 10..]);
        let (hz, first) = partial(&magnitudes, 220.0, 20.0);
        assert!((hz - 220.0).abs() < 0.3, "A3 comes out at {hz} Hz");
        let (hz, second) = partial(&magnitudes, 440.0, 20.0);
        assert!((hz - 440.0).abs() < 0.5, "its octave comes out at {hz} Hz");
        assert!(
            (0.3..0.6).contains(&(second / first)),
            "saw balance {}",
            second / first
        );
        // It still dies away like the bell it came from.
        let early = rms(&sound[SECOND / 10..SECOND / 4]);
        let late = rms(&sound[3 * SECOND / 2..]);
        assert!(
            late < 0.4 * early,
            "the bell does not decay: {early} to {late}"
        );

        // A stiff bar: partials stretched out of tune are followed, not taken for noise.
        let stiffness = 0.0008;
        let bar: Vec<Frame> = (0..SECOND)
            .map(|n| {
                let t = n as f32 / RATE;
                let wave: f32 = (1..=12)
                    .map(|k| (TAU * partial_hz(root, stiffness, k as f32) * t).sin() / k as f32)
                    .sum();
                [0.3 * wave * (-3.0 * t).exp(); 2]
            })
            .collect();
        let bar = TimbreDna::from_audio("bar", &bar, None);
        assert!(
            (bar.harmonic_inharmonicity / stiffness - 1.0).abs() < 0.05,
            "stiffness {} for {stiffness}",
            bar.harmonic_inharmonicity
        );
        let (partials, noise) = (&bar.harmonic_env[8], &bar.noise_env[8]);
        assert!((partials[11] / partials[0] * 12.0 - 1.0).abs() < 0.12);
        let tone: f32 = partials.iter().map(|x| x * x).sum();
        let between: f32 = noise.iter().map(|x| x * x).sum();
        assert!(
            between < 0.01 * tone,
            "the bar reads as noise: {between} in {tone}"
        );

        // Sounds without a pitch, or without anything, are no trouble.
        let empty = TimbreDna::from_audio("empty", &[], None);
        assert_eq!(empty, TimbreDna::silent("empty"));
        let mut rng = Rng(7);
        let hiss: Vec<Frame> = (0..SECOND)
            .map(|_| [0.3 * rng.bipolar(), 0.3 * rng.bipolar()])
            .collect();
        assert_eq!(detect_root_hz(&hiss), None);
        let breath = TimbreDna::from_audio("hiss", &hiss, None);
        let harmonic: f32 = breath.harmonic_env[8].iter().map(|x| x * x).sum();
        let noise: f32 = breath.noise_env[8].iter().map(|x| x * x).sum();
        assert!(
            noise > harmonic,
            "hiss reads as tone: {harmonic} against {noise}"
        );
        // One second of sound is one second of DNA.
        assert_eq!(breath.noise_env[DNA_FRAMES - 1], [0.0; NOISE_BANDS]);
        assert_eq!(breath.harmonic_env[DNA_FRAMES - 1], [0.0; HARMONICS]);
        engine.set_corner(3, Arc::new(breath));
        let params = ChimeraParams {
            morph_x: 1.0,
            morph_y: 1.0,
            ..ChimeraParams::default()
        };
        engine.all_notes_off();
        engine.note_on(A3, 0.0, 0.9);
        let audio = render(&mut engine, &params, SECOND / 2);
        assert!(all_finite(&audio));
        assert!(
            rms(&mono(&audio[SECOND / 4..])) > 0.01,
            "the hiss corner is silent"
        );
    }

    #[test]
    fn continuous_cents_and_sustain_work() {
        const D4: u8 = 62;
        let params = ChimeraParams::default();
        let pitch_of = |cents: f32| {
            let mut engine = engine_of([Archetype::BronzeReed; 4]);
            engine.note_on(D4, cents, 0.8);
            let audio = mono(&render(&mut engine, &params, SECOND));
            partial(&spectrum(&audio[SECOND / 4..]), 298.0, 14.0).0
        };
        let (plain, sharp) = (pitch_of(0.0), pitch_of(50.0));
        assert!((plain - 293.665).abs() < 0.3, "D4 plays at {plain} Hz");
        let cents = 1200.0 * (sharp / plain).log2();
        assert!(
            (cents - 50.0).abs() < 1.0,
            "a quarter tone up is {cents} cents"
        );

        // With the pedal down a released key keeps sounding until the pedal lifts.
        let mut engine = engine_of([Archetype::ElectricBow; 4]);
        engine.set_sustain(true);
        engine.note_on(D4, 0.0, 0.8);
        let held = rms(&mono(&render(&mut engine, &params, SECOND)[SECOND / 2..]));
        engine.note_off(D4);
        let pedalled = rms(&mono(&render(&mut engine, &params, SECOND)[SECOND / 2..]));
        assert!(
            pedalled > 0.8 * held,
            "the pedal let go: {held} to {pedalled}"
        );
        engine.set_sustain(false);
        let released = render(&mut engine, &params, SECOND);
        assert!(rms(&mono(&released[SECOND / 2..])) < 1e-4);
        assert!(!engine.sounding());
        assert_eq!(engine.render_frame(&params), [0.0; 2]);

        // Without the pedal the key itself ends the note.
        engine.note_on(D4, 0.0, 0.8);
        render(&mut engine, &params, SECOND / 2);
        assert!(engine.sounding());
        engine.note_off(D4);
        render(&mut engine, &params, SECOND);
        assert!(!engine.sounding());
    }

    #[test]
    fn polyphony_steals_bends_and_glides_without_clicks() {
        // Sixteen held notes, then sixteen more that each have to steal a voice. Pure low
        // tones move little from one sample to the next, so a voice cut off mid-wave shows.
        let mut engine = ChimeraEngine::with_corners([(); 4].map(|_| Arc::new(sine(0.8))));
        let params = ChimeraParams::default();
        let mut audio = Vec::new();
        for note in 0..32u8 {
            engine.note_on(33 + note, 0.0, 1.0);
            audio.extend(render(&mut engine, &params, SECOND / 20));
        }
        assert!(all_finite(&audio));
        let stolen = &audio[audio.len() / 2..];
        assert!(rms(&mono(stolen)) > 0.1);
        assert!(
            largest_step(stolen) < 0.08,
            "stealing clicks: a step of {}",
            largest_step(stolen)
        );

        // Everything at once stays finite and ends in silence.
        let mut engine = engine_of([
            Archetype::ElectricBow,
            Archetype::ThroatChoir,
            Archetype::IceMarimba,
            Archetype::VaporBrass,
        ]);
        let params = ChimeraParams {
            mutate: 1.0,
            orbit_depth: 1.0,
            orbit_rate_hz: 8.0,
            orbit_shape: OrbitShape::Chaos,
            attack_graft: 1.0,
            attack_corner: AttackCorner::C,
            body_warp: -1.0,
            formant_shift: 24.0,
            breath: 1.0,
            resonance: 8.0,
            cutoff_hz: 900.0,
            ..ChimeraParams::default()
        };
        let mut audio = Vec::new();
        for note in 0..40u8 {
            engine.note_on(30 + 2 * note, 7.0 * note as f32, 1.0);
            audio.extend(render(&mut engine, &params, SECOND / 25));
        }
        assert!(all_finite(&audio));
        assert!(rms(&mono(&audio)) > 0.01);
        engine.all_notes_off();
        render(&mut engine, &params, SECOND);
        assert!(!engine.sounding());

        // A bend of two semitones and a glide from the octave below both land in tune.
        let params = ChimeraParams {
            glide_ms: 200.0,
            ..ChimeraParams::default()
        };
        let mut engine = engine_of([Archetype::BronzeReed; 4]);
        engine.note_on(A3 - 12, 0.0, 0.8);
        render(&mut engine, &params, SECOND / 10);
        engine.note_off(A3 - 12);
        engine.note_on(A3, 0.0, 0.8);
        let gliding = mono(&render(&mut engine, &params, SECOND / 10));
        let crossings = |signal: &[f32]| {
            signal
                .windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count()
        };
        render(&mut engine, &params, SECOND);
        let arrived = mono(&render(&mut engine, &params, SECOND));
        assert!(crossings(&gliding[..SECOND / 20]) < crossings(&arrived[..SECOND / 20]));
        let (hz, _) = partial(&spectrum(&arrived), 220.0, 20.0);
        assert!((hz - 220.0).abs() < 0.3, "the glide lands at {hz} Hz");
        engine.set_pitch_bend(2.0);
        render(&mut engine, &params, SECOND / 10);
        let bent = mono(&render(&mut engine, &params, SECOND));
        let (hz, _) = partial(&spectrum(&bent), 246.94, 12.0);
        assert!((hz - 246.94).abs() < 0.3, "two semitones up is {hz} Hz");
    }

    #[test]
    fn short_silent_audio_and_resonance_jumps_stay_clean() {
        // Very short and silent audio inputs must analyze cleanly with finite DNA.
        for len in [0usize, 1, 2, 16, 128, 511] {
            let frames: Vec<Frame> = (0..len)
                .map(|i| {
                    let s = 0.5 * (TAU * 330.0 * i as f32 / RATE).sin();
                    [s, -s]
                })
                .collect();
            let dna = TimbreDna::from_audio("short", &frames, None);
            assert!(
                dna.harmonic_env
                    .iter()
                    .flatten()
                    .chain(dna.noise_env.iter().flatten())
                    .chain(&dna.attack_burst)
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            );
            assert!((5.0..=180.0).contains(&dna.attack_decay_ms));
        }

        // Jumping resonance abruptly from 0.7 to 8.0 on a held note must stay smooth.
        let mut engine = engine_of([Archetype::BronzeReed; 4]);
        let mut params = ChimeraParams {
            cutoff_hz: 1200.0,
            resonance: 0.707,
            ..ChimeraParams::default()
        };
        engine.note_on(A3, 0.0, 0.8);
        let settled = render(&mut engine, &params, SECOND / 4);
        let calm = largest_step(&settled[SECOND / 8..]);
        params.resonance = 8.0;
        let jumped = render(&mut engine, &params, SECOND / 8);
        assert!(all_finite(&jumped));
        assert!(
            largest_step(&jumped[..512]) < calm * 3.0 + 0.05,
            "resonance jump spiked: {} vs calm {calm}",
            largest_step(&jumped[..512])
        );
    }
}
