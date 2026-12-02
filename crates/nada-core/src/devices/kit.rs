//! Built-in multi-world, Indian sacred, and neural-organic percussion engine for Nada Shesha.
//!
//! Nine deeply layered drum & percussion worlds (zero external WAVs required, and pairs
//! seamlessly with `kala`, `drums` samples, and Lyria-generated percussion layers):
//! - `midwest_emo`: warm acoustic indie/emo maple kit
//! - `imagine_lovers`: punchy progressive trance / Nordic synth-pop kit
//! - `naruto_taiko`: thunderous O-Daiko, Shime-Daiko, Hyoshigi wood clacks
//! - `indian_sacred`: Tabla Bayan (authentic heel-pressure pitch glide), Tabla Dayan (Syahi
//!   harmonic-locked 1:2:3:4:5 partials), Mridangam, Ghatam clay pot, Dhol, Kanjira, Ghungroo/Manjira
//! - `neural_ritual`: radically transforming 3-layer organic-neural percussion where a living
//!   6-neuron continuous-time reservoir evolves membrane resonance, saturation & timbre across hits
//! - `psy_shpongle`: psychedelic world-fusion kit fusing psy-kick, Bayan bends, water-drop glides,
//!   obsidian FM snaps & temple bells
//!
//! Standard Western GM MIDI pitches (35..57: kick, rim, snare, clap, brush snare, hats, toms,
//! crashes, ride, ride bell, tambourine, splash, cowbell, shaker; 50/52/56 map to O-Daiko /
//! Shime-Daiko / Hyoshigi in `naruto_taiko`) plus always-available pitches in EVERY style:
//! 58/59 Tabla Bayan (Ge), 60/61 Tabla Dayan (Na/Tin), 62 Tabla Dayan (Tun), 63 Ghatam,
//! 64 Mridangam, 65 Dhol, 66 Kanjira, 67 Ghungroo, 68..73 alien shots, and 74..76 Taiko/Hyoshigi.

use crate::Frame;
use crate::dsp::{AdAaTanh, SvfMono, drum_clip, zap};
use std::f32::consts::TAU;

const RATE: f32 = crate::SAMPLE_RATE as f32;
const STEAL_JOIN: u32 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitStyle {
    MidwestEmo,
    ImagineLovers,
    NarutoTaiko,
    IndianSacred,
    NeuralRitual,
    PsyShpongle,
    Nacht808,
    FluisterGroove,
    MetaalEnGlas,
}

// All three profiles drive the same oscillators, filters, choke and steal paths.
struct HipHopKit {
    snare: (f32, f32, f32), // shell Hz, shell decay s, wire decay s
    hat: (f32, f32, f32),   // closed/open decay s, tone multiplier
    choke_s: f32,
}

impl KitStyle {
    /// Index in the device registry's ordered style choices.
    pub fn from_index(index: u8) -> Self {
        match index {
            1 => Self::ImagineLovers,
            2 => Self::NarutoTaiko,
            3 => Self::IndianSacred,
            4 => Self::NeuralRitual,
            5 => Self::PsyShpongle,
            6 => Self::Nacht808,
            7 => Self::FluisterGroove,
            8 => Self::MetaalEnGlas,
            _ => Self::MidwestEmo,
        }
    }

    /// The actual drum voice triggered by a MIDI key on this kit.
    pub fn piece(self, pitch: u8) -> Piece {
        map_piece(pitch, self)
    }

    // Onset and settled pitch in Hz, sweep and decay in seconds, beater level.
    fn kick(self) -> (f32, f32, f32, f32, f32) {
        match self {
            Self::MidwestEmo => (178., 52., 0.022, 0.18, 0.26),
            Self::ImagineLovers => (242., 46., 0.017, 0.22, 0.38),
            Self::PsyShpongle => (310., 48., 0.013, 0.19, 0.44),
            Self::NarutoTaiko => (142., 44., 0.032, 0.42, 0.22),
            Self::NeuralRitual | Self::IndianSacred => (195., 49., 0.024, 0.26, 0.30),
            Self::Nacht808 => (213., 55., 0.012, 0.080, 0.44),
            Self::FluisterGroove => (133., 58., 0.017, 0.061, 0.12),
            Self::MetaalEnGlas => (254., 51., 0.010, 0.069, 0.48),
        }
    }

    fn hip_hop(self) -> Option<&'static HipHopKit> {
        match self {
            Self::Nacht808 => Some(&HipHopKit {
                snare: (218., 0.052, 0.071),
                hat: (0.020, 0.105, 1.04),
                choke_s: 0.008,
            }),
            Self::FluisterGroove => Some(&HipHopKit {
                snare: (261., 0.046, 0.028),
                hat: (0.015, 0.065, 0.83),
                choke_s: 0.009,
            }),
            Self::MetaalEnGlas => Some(&HipHopKit {
                snare: (244., 0.039, 0.052),
                hat: (0.012, 0.085, 1.11),
                choke_s: 0.008,
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct KitParams {
    pub style: KitStyle,
    pub punch: f32,
    pub tone: f32,
    pub snare_wire: f32,
    pub room: f32,
    pub taiko_depth: f32,
    pub neural_morph: f32,
    pub gain_db: f32,
    pub clip: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Kick,
    Snare,
    BrushSnare,
    Rim,
    Clap,
    ClosedHat,
    PedalHat,
    OpenHat,
    TomLow,
    TomMid,
    TomHigh,
    Crash,
    Splash,
    Ride,
    RideBell,
    Tambourine,
    Cowbell,
    Shaker,
    TaikoDeep,
    TaikoHigh,
    Hyoshigi,
    // Dedicated Indian sacred & organic-neural percussion pieces
    TablaBayan,
    TablaDayanNa,
    TablaDayanTun,
    Ghatam,
    Mridangam,
    Dhol,
    Kanjira,
    Ghungroo,
    // Brand-new "Sounds from another universe" never-existed alien percussion shots (MIDI 68..73)!
    LiquidMercuryDrop,
    GlassImplosion,
    NeuralCymbalFold,
    SubQuakePulse,
    QuantumRimFracture,
    BreathGongHalo,
}

impl Piece {
    fn dry_in_hip_hop(self) -> bool {
        matches!(
            self,
            Self::Kick
                | Self::Snare
                | Self::Rim
                | Self::BrushSnare
                | Self::Clap
                | Self::ClosedHat
                | Self::PedalHat
                | Self::OpenHat
        )
    }
}

fn map_piece(pitch: u8, style: KitStyle) -> Piece {
    // Dedicated ethnic / Indian / never-existed alien shots ALWAYS available in every kit style!
    // Standard Western GM 50 (High Tom) & 52 (Chinese Crash) stay Western except in NarutoTaiko.
    match pitch {
        56 if style == KitStyle::MetaalEnGlas => return Piece::GlassImplosion,
        50 if style == KitStyle::NarutoTaiko => return Piece::TaikoDeep,
        52 if style == KitStyle::NarutoTaiko => return Piece::TaikoHigh,
        56 if style == KitStyle::NarutoTaiko => return Piece::Hyoshigi,
        58 | 59 => return Piece::TablaBayan,
        60 | 61 => return Piece::TablaDayanNa,
        62 => return Piece::TablaDayanTun,
        63 => return Piece::Ghatam,
        64 => return Piece::Mridangam,
        65 => return Piece::Dhol,
        66 => return Piece::Kanjira,
        67 => return Piece::Ghungroo,
        68 => return Piece::LiquidMercuryDrop,
        69 => return Piece::GlassImplosion,
        70 => return Piece::NeuralCymbalFold,
        71 => return Piece::SubQuakePulse,
        72 => return Piece::QuantumRimFracture,
        73 => return Piece::BreathGongHalo,
        74 => return Piece::TaikoDeep,
        75 => return Piece::TaikoHigh,
        76 => return Piece::Hyoshigi,
        _ => {}
    }
    // Standard Western percussion available cleanly in every Western/Neural kit, while IndianSacred
    // maps GM 35..51 onto Indian drums and keeps 53..57 Western/studio accessible!
    if style == KitStyle::IndianSacred {
        return match pitch {
            35 | 36 => Piece::TablaBayan,
            37 => Piece::Ghatam,
            38 | 40 => Piece::TablaDayanNa,
            39 => Piece::Kanjira,
            41 | 43 => Piece::Dhol,
            42 | 44 => Piece::Ghungroo,
            45 | 47 => Piece::Mridangam,
            46 => Piece::Ghungroo,
            48 => Piece::TablaDayanTun,
            49 => Piece::Ghungroo,
            51 => Piece::TablaDayanTun,
            53 => Piece::RideBell,
            54 => Piece::Tambourine,
            55 => Piece::Splash,
            56 => Piece::Cowbell,
            57 => Piece::Shaker,
            _ if pitch < 40 => Piece::TablaBayan,
            _ => Piece::TablaDayanNa,
        };
    }
    if style == KitStyle::PsyShpongle {
        return match pitch {
            35 | 36 => Piece::Kick,
            37 => Piece::Ghatam,
            38 => Piece::TablaDayanNa,
            39 => Piece::Clap,
            40 => Piece::BrushSnare,
            41 | 43 => Piece::TablaBayan,
            42 => Piece::ClosedHat,
            44 => Piece::PedalHat,
            45 | 47 => Piece::Mridangam,
            46 => Piece::OpenHat,
            48 => Piece::TablaDayanTun,
            49 => Piece::Ghungroo,
            51 => Piece::Kanjira,
            53 => Piece::RideBell,
            54 => Piece::Tambourine,
            55 => Piece::Splash,
            56 => Piece::Cowbell,
            57 => Piece::Shaker,
            _ if pitch < 40 => Piece::Kick,
            _ => Piece::TablaDayanNa,
        };
    }
    match pitch {
        35 | 36 => Piece::Kick,
        37 => Piece::Rim,
        38 => Piece::Snare,
        39 => Piece::Clap,
        40 => Piece::BrushSnare,
        42 => Piece::ClosedHat,
        44 => Piece::PedalHat,
        46 => Piece::OpenHat,
        41 | 43 => Piece::TomLow,
        45 | 47 => Piece::TomMid,
        48 | 50 => Piece::TomHigh,
        49 | 52 => Piece::Crash,
        51 | 59 => Piece::Ride,
        53 => Piece::RideBell,
        54 => Piece::Tambourine,
        55 => Piece::Splash,
        56 => Piece::Cowbell,
        57 => Piece::Shaker,
        _ if pitch < 40 => Piece::Kick,
        _ if pitch < 48 => Piece::Snare,
        _ => Piece::Ride,
    }
}

/// Living 6-neuron continuous-time Echo-State reservoir that remembers hit density, velocity,
/// and rhythmic tension so percussion organically transforms over 8–32 bars without repeating flatly.
struct NeuralPercReservoir {
    state: [f32; 6],
    hit_count: u32,
}

impl NeuralPercReservoir {
    fn new() -> Self {
        Self {
            state: [0.12, -0.08, 0.05, -0.14, 0.09, -0.04],
            hit_count: 0,
        }
    }

    /// Excite the reservoir on every drum hit and return organic modulation tuple:
    /// `(pitch_micro_ratio, brightness_shift, harmonic_fold_drive, tail_bloom)`
    fn excite(&mut self, piece_id: usize, velocity: f32, morph: f32) -> (f32, f32, f32, f32) {
        self.hit_count = self.hit_count.wrapping_add(1);
        let vel = if velocity.is_finite() {
            velocity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let m = if morph.is_finite() {
            morph.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if m <= 0.001 {
            return (1.0, 0.0, 0.0, 1.0);
        }
        // Skew-symmetric + coupled recurrent weights -> bounded chaotic evolution!
        const W: [[f32; 6]; 6] = [
            [0.35, -0.58, 0.22, 0.14, -0.26, 0.18],
            [0.56, 0.32, -0.45, 0.20, 0.15, -0.24],
            [-0.24, 0.48, 0.30, -0.52, 0.19, 0.12],
            [-0.16, -0.22, 0.50, 0.34, -0.44, 0.21],
            [0.28, -0.14, -0.18, 0.46, 0.32, -0.48],
            [-0.19, 0.26, -0.14, -0.20, 0.52, 0.30],
        ];
        let mut next = [0.0f32; 6];
        let phase_inject = (self.hit_count as f32 * 0.37 + piece_id as f32 * 0.71).sin();
        for (i, slot) in next.iter_mut().enumerate() {
            let mut acc = 0.0f32;
            for (j, &s) in self.state.iter().enumerate() {
                acc += W[i][j] * s;
            }
            let inp = if i == piece_id % 6 {
                vel * 0.95
            } else {
                phase_inject * vel * 0.32
            };
            let v = (0.42 * self.state[i] + 0.58 * (acc + inp)).tanh();
            *slot = if v.is_finite() { v } else { 0.0 };
        }
        self.state = next;

        let pitch_ratio = 2.0_f32.powf((self.state[0] * 0.28 * m) / 12.0); // subtle ±28c organic life
        let bright_shift = self.state[1] * 0.45 * m;
        let neural_drive =
            ((self.state[2].abs() * 0.65 + self.state[3].max(0.0) * 0.45) * m).clamp(0.0, 1.0);
        let tail_bloom = (1.0 + self.state[4] * 0.32 * m).clamp(0.68, 1.42);
        (pitch_ratio, bright_shift, neural_drive, tail_bloom)
    }
}

struct HitVoice {
    active: bool,
    piece: Piece,
    age_s: f32,
    duration_s: f32,
    velocity: f32,
    pan: f32,
    pitch_mod: f32,
    tuning_ratio: f32,
    bright_mod: f32,
    neural_drive: f32,
    tail_bloom: f32,
    phase: f32,
    phase2: f32,
    phase3: f32,
    metal_phases: [f32; 6],
    rng: u32,
    svf1: SvfMono,
    svf2: SvfMono,
    shaper: AdAaTanh,
    morph_shaper: AdAaTanh,
    last: Frame,
    cut: Frame,
    cut_left: u32,
}

impl HitVoice {
    fn new(seed: u32) -> Self {
        Self {
            active: false,
            piece: Piece::Kick,
            age_s: 0.0,
            duration_s: 0.5,
            velocity: 0.0,
            pan: 0.0,
            pitch_mod: 1.0,
            tuning_ratio: 1.0,
            bright_mod: 0.0,
            neural_drive: 0.0,
            tail_bloom: 1.0,
            phase: 0.0,
            phase2: 0.0,
            phase3: 0.0,
            metal_phases: [0.0; 6],
            rng: seed.max(1),
            svf1: SvfMono::default(),
            svf2: SvfMono::default(),
            shaper: AdAaTanh::default(),
            morph_shaper: AdAaTanh::default(),
            last: [0.; 2],
            cut: [0.; 2],
            cut_left: 0,
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        2.0 * (self.rng as f32 / u32::MAX as f32) - 1.0
    }

    fn trigger(
        &mut self,
        piece: Piece,
        velocity: f32,
        style: KitStyle,
        neural: (f32, f32, f32, f32),
    ) {
        if self.active {
            self.cut = self.last;
            self.cut_left = STEAL_JOIN;
        }
        self.active = true;
        self.piece = piece;
        self.age_s = 0.0;
        self.velocity = velocity.clamp(0.04, 1.0);
        self.pitch_mod = neural.0;
        self.bright_mod = neural.1;
        self.neural_drive = neural.2;
        self.tail_bloom = neural.3;
        self.phase = 0.0;
        self.phase2 = 0.0;
        self.phase3 = 0.0;
        self.metal_phases = [0.0; 6];
        self.svf1.reset();
        self.svf2.reset();
        self.shaper.reset();
        self.morph_shaper.reset();
        self.pan = match piece {
            Piece::Kick | Piece::TaikoDeep | Piece::Dhol | Piece::SubQuakePulse => 0.0,
            Piece::Snare | Piece::BrushSnare | Piece::Clap => 0.04,
            Piece::TablaBayan => -0.14,
            Piece::TablaDayanNa => 0.22,
            Piece::TablaDayanTun => 0.28,
            Piece::Ghatam => -0.32,
            Piece::Mridangam => 0.16,
            Piece::Kanjira => -0.36,
            Piece::Ghungroo | Piece::Tambourine => 0.34,
            Piece::Rim | Piece::Cowbell => -0.18,
            Piece::ClosedHat | Piece::PedalHat | Piece::OpenHat | Piece::Shaker => -0.26,
            Piece::TomHigh => -0.24,
            Piece::TomMid => 0.14,
            Piece::TomLow => 0.34,
            Piece::Crash | Piece::Splash => -0.40,
            Piece::Ride | Piece::RideBell => 0.36,
            Piece::TaikoHigh => -0.22,
            Piece::Hyoshigi => 0.28,
            Piece::LiquidMercuryDrop => 0.30,
            Piece::GlassImplosion => -0.28,
            Piece::NeuralCymbalFold => 0.44,
            Piece::QuantumRimFracture => -0.34,
            Piece::BreathGongHalo => 0.18,
        };
        if style.hip_hop().is_some() && piece.dry_in_hip_hop() {
            self.pan = 0.;
        }
        let base_dur = match piece {
            Piece::Kick => match style {
                KitStyle::ImagineLovers | KitStyle::PsyShpongle => 0.36,
                KitStyle::MidwestEmo | KitStyle::NeuralRitual => 0.34,
                KitStyle::NarutoTaiko => 0.65,
                KitStyle::IndianSacred => 0.50,
                KitStyle::Nacht808 | KitStyle::FluisterGroove | KitStyle::MetaalEnGlas => 0.30,
            },
            Piece::Snare => 0.36,
            Piece::BrushSnare => 0.26,
            Piece::Rim => 0.14,
            Piece::Clap => 0.28,
            Piece::ClosedHat => 0.09,
            Piece::PedalHat => 0.075,
            Piece::OpenHat => 0.44,
            Piece::TomLow => 0.56,
            Piece::TomMid => 0.44,
            Piece::TomHigh => 0.36,
            Piece::Crash => 1.85,
            Piece::Splash => 0.55,
            Piece::Ride => 1.15,
            Piece::RideBell => 0.78,
            Piece::Tambourine => 0.32,
            Piece::Cowbell => 0.28,
            Piece::Shaker => 0.11,
            Piece::TaikoDeep => 1.38,
            Piece::TaikoHigh => 0.48,
            Piece::Hyoshigi => 0.22,
            Piece::TablaBayan => 0.68,
            Piece::TablaDayanNa => 0.44,
            Piece::TablaDayanTun => 0.62,
            Piece::Ghatam => 0.42,
            Piece::Mridangam => 0.52,
            Piece::Dhol => 0.72,
            Piece::Kanjira => 0.34,
            Piece::Ghungroo => 0.48,
            Piece::LiquidMercuryDrop => 0.58,
            Piece::GlassImplosion => 0.42,
            Piece::NeuralCymbalFold => 1.15,
            Piece::SubQuakePulse => 0.85,
            Piece::QuantumRimFracture => 0.36,
            Piece::BreathGongHalo => 1.65,
        };
        self.duration_s = if self.tail_bloom.is_finite() {
            (base_dur * self.tail_bloom).clamp(0.07, 2.4)
        } else {
            base_dur.clamp(0.07, 2.4)
        };
    }

    #[inline]
    fn render(&mut self, p: &KitParams) -> Frame {
        if !self.active {
            return [0.0; 2];
        }
        let t = self.age_s;
        self.age_s += 1.0 / RATE;
        if !t.is_finite() || !self.duration_s.is_finite() || t >= self.duration_s {
            self.active = false;
            return [0.0; 2];
        }

        let tone_mul = 2.0_f32.powf((p.tone + self.bright_mod * 0.45) * 0.45) * self.pitch_mod;
        let vel_bright = 0.62 + 0.58 * self.velocity.powf(0.75);
        let n = self.noise();

        let mut sig = match self.piece {
            Piece::Kick => {
                let (f_start, f_end, sweep_ms, decay_s, click_amt) = p.style.kick();
                let hz = (f_end + (f_start - f_end) * (-t / sweep_ms).exp()) * tone_mul.sqrt();
                self.phase = (self.phase + hz / RATE).fract();
                let body = (TAU * self.phase).sin() * (-t / (decay_s * self.tail_bloom)).exp();
                let (_, beater, _) = self.svf1.process(n, 2750.0 * tone_mul * vel_bright, 1.4);
                let beater = beater * (-t / 0.0045).exp() * click_amt * (0.4 + p.punch);
                self.shaper
                    .process((body * (1.12 + 0.52 * p.punch) + beater) * 1.15)
                    * 0.92
            }
            Piece::Snare => {
                let (shell_hz, decay_s, wire_decay) = match p.style {
                    KitStyle::MidwestEmo => (196.0, 0.11, 0.17),
                    KitStyle::ImagineLovers => (222.0, 0.09, 0.19),
                    KitStyle::NarutoTaiko => (176.0, 0.14, 0.16),
                    KitStyle::NeuralRitual => (208.0, 0.13, 0.21),
                    style => style.hip_hop().map_or((205.0, 0.11, 0.18), |kit| kit.snare),
                };
                let hz = (shell_hz + 140.0 * (-t / 0.008).exp()) * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.58) / RATE).fract();
                let shell = ((TAU * self.phase).sin() + 0.36 * (TAU * self.phase2).sin())
                    * (-t / decay_s).exp()
                    * 0.58;
                let (_, _, wire_hp) = self.svf1.process(n, 3300.0 * tone_mul * vel_bright, 0.9);
                let wire = wire_hp
                    * (-t / (wire_decay * self.tail_bloom)).exp()
                    * (0.45 + 0.65 * p.snare_wire);
                let (_, crack_band, _) = self.svf2.process(n, 1900.0 * vel_bright, 1.6);
                let crack = crack_band * (-t / 0.006).exp() * (0.45 + 0.5 * p.punch);
                // One delayed hand layer on the snare itself. Its event stays on-grid.
                let clap = if p.style == KitStyle::Nacht808 && t >= 0.010 {
                    (0.85 * crack_band + 0.30 * wire_hp) * (-(t - 0.010) / 0.034).exp()
                } else {
                    0.
                };
                self.shaper.process((shell + wire + crack + clap) * 1.2) * 0.78
            }
            Piece::Rim => {
                let hz = 420.0 * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 2.38) / RATE).fract();
                let wood = ((TAU * self.phase).sin() + 0.6 * (TAU * self.phase2).sin())
                    * (-t / 0.025).exp();
                let (_, tick, _) = self.svf1.process(n, 3200.0 * vel_bright, 2.2);
                (wood * 0.65 + tick * (-t / 0.004).exp() * 0.55) * 0.75
            }
            Piece::Clap => {
                let burst = if t < 0.011 {
                    (-t / 0.004).exp()
                } else if t < 0.022 {
                    (-(t - 0.011) / 0.004).exp()
                } else if t < 0.033 {
                    (-(t - 0.022) / 0.005).exp()
                } else {
                    (-(t - 0.033) / (0.095 * self.tail_bloom)).exp() * 0.85
                };
                let (_, band, _) = self.svf1.process(n, 1450.0 * tone_mul, 1.3);
                let (_, _, air) = self.svf2.process(n, 4600.0, 0.8);
                (band * 1.35 + air * 0.45 * p.snare_wire) * burst * 0.68
            }
            Piece::ClosedHat | Piece::OpenHat => {
                let modes = [4032., 5291., 7023., 8657., 10730., 13280.];
                let profile = p.style.hip_hop();
                let hat_tone = tone_mul * self.tuning_ratio * profile.map_or(1., |k| k.hat.2);
                // Keep the highest partial below Nyquist even for hand-edited cents.
                let metal = metal_modes(&mut self.metal_phases, modes, hat_tone.min(1.75));
                let mix = metal * 0.075 + n * 0.45;
                let (_, _, hp) = self.svf1.process(mix, 7200.0 * hat_tone * vel_bright, 0.9);
                let decay = if self.piece == Piece::ClosedHat {
                    match p.style {
                        KitStyle::ImagineLovers | KitStyle::PsyShpongle => 0.026,
                        _ => profile.map_or(0.036, |k| k.hat.0),
                    }
                } else {
                    profile.map_or(0.22, |k| k.hat.1) * self.tail_bloom
                };
                hp * (-t / decay).exp() * 0.52
            }
            Piece::TomLow | Piece::TomMid | Piece::TomHigh => {
                let (base, dec) = match self.piece {
                    Piece::TomLow => (92.0, 0.28),
                    Piece::TomMid => (134.0, 0.22),
                    _ => (182.0, 0.18),
                };
                let hz = (base + base * 0.65 * (-t / 0.022).exp()) * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                let skin = (TAU * self.phase).sin() * (-t / (dec * self.tail_bloom)).exp();
                let (_, stick, _) = self.svf1.process(n, 1800.0 * vel_bright, 1.5);
                self.shaper
                    .process(skin * 0.95 + stick * (-t / 0.005).exp() * 0.35)
                    * 0.78
            }
            Piece::Crash | Piece::Ride => {
                let (modes, cut, dec, ping_hz) = if self.piece == Piece::Crash {
                    (
                        [2791., 4073., 5629., 7463., 9811., 12251.],
                        4600.,
                        0.72,
                        3200.,
                    )
                } else {
                    (
                        [3611., 4877., 6491., 8179., 10583., 12983.],
                        6200.,
                        0.42,
                        4100.,
                    )
                };
                let metal = metal_modes(&mut self.metal_phases, modes, tone_mul);
                let src = metal * 0.085 + n * 0.48;
                let (_, _, wash) = self.svf1.process(src, cut * tone_mul, 0.75);
                let (_, ping, _) = self.svf2.process(src, ping_hz * tone_mul, 4.5);
                (wash * (-t / (dec * self.tail_bloom)).exp() + ping * (-t / 0.08).exp() * 0.45)
                    * 0.46
            }
            Piece::TaikoDeep => {
                let depth_mul = 0.78 + 0.45 * p.taiko_depth;
                let f_end = 48.0 * (1.12 - 0.25 * p.taiko_depth) * tone_mul.sqrt();
                let hz = f_end + 85.0 * (-t / 0.036).exp();
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.59) / RATE).fract();
                self.phase3 = (self.phase3 + (hz * 0.5) / RATE).fract();
                let boom = ((TAU * self.phase).sin() + 0.32 * (TAU * self.phase2).sin())
                    * (-t / (0.48 * depth_mul * self.tail_bloom)).exp();
                let sub = (TAU * self.phase3).sin() * (-t / 0.62).exp() * 0.45 * p.taiko_depth;
                let (_, rim, _) = self.svf1.process(n, 1250.0, 1.8);
                self.shaper.process(
                    (boom * 1.15 + sub + rim * (-t / 0.011).exp() * (0.45 + 0.55 * p.punch)) * 1.1,
                ) * 0.94
            }
            Piece::TaikoHigh => {
                let hz = (188.0 + 130.0 * (-t / 0.014).exp()) * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.67) / RATE).fract();
                let skin = ((TAU * self.phase).sin() + 0.42 * (TAU * self.phase2).sin())
                    * (-t / 0.15).exp();
                let (_, bachi, _) = self.svf1.process(n, 2600.0, 1.8);
                self.shaper
                    .process((skin + bachi * (-t / 0.007).exp() * 0.62) * 1.25)
                    * 0.82
            }
            Piece::Hyoshigi => {
                let hz = 1620.0 * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.37) / RATE).fract();
                let clack = ((TAU * self.phase).sin() + 0.72 * (TAU * self.phase2).sin())
                    * (-t / 0.045).exp();
                let (_, snap, _) = self.svf1.process(n, 3600.0, 2.4);
                (clack * 0.7 + snap * (-t / 0.005).exp() * 0.55) * 0.78
            }
            // --- AUTHENTIC INDIAN SACRED & ORGANIC PERCUSSION PHYSICS ---
            Piece::TablaBayan => {
                // Copper bass tabla (Ge/Ga): unmistakable upward wrist/heel-pressure vocal glide!
                // Starts around 82 Hz, rises smoothly +4..+7 semitones (up to ~135 Hz) over 95 ms,
                // then relaxes gracefully like a breathing human voice.
                let base_hz =
                    (84.0 * (1.06 - 0.18 * p.taiko_depth)) * tone_mul.sqrt() * self.tuning_ratio;
                let bend_up = (1.0 - (-t / 0.055).exp()) * (-t / 0.24).exp();
                let heel_pressure = (0.38 + 0.48 * self.velocity) * (0.7 + 0.45 * p.punch);
                let hz = base_hz * (1.0 + heel_pressure * bend_up);
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.98) / RATE).fract();
                let membrane = (TAU * self.phase).sin() * (-t / (0.30 * self.tail_bloom)).exp()
                    + 0.34 * (TAU * self.phase2).sin() * (-t / 0.14).exp();
                let (_, palm, _) = self.svf1.process(n, 680.0 * vel_bright, 1.5);
                let slap = palm * (-t / 0.009).exp() * 0.38;
                self.shaper.process((membrane * 1.15 + slap) * 1.05) * 0.92
            }
            Piece::TablaDayanNa | Piece::TablaDayanTun => {
                // Treble wood tabla with black Syahi iron-paste loading:
                // Both Na (rim) and Tun (open center) sound on the SAME drum pitch,
                // differing by harmonic emphasis and decay rather than pitch offset.
                let is_tun = self.piece == Piece::TablaDayanTun;
                let base_hz = 261.63 * tone_mul * self.tuning_ratio;
                let hz = base_hz * (1.0 + 0.035 * (-t / 0.012).exp());
                self.phase = (self.phase + hz / RATE).fract();
                let w = TAU * self.phase;
                let (a1, a2, a3, a4, a5, d1, d2) = if is_tun {
                    (1.0, 0.56, 0.26, 0.14, 0.06, 0.34, 0.20)
                } else {
                    // Crisp Na/Tin ring: strong 2nd & 3rd syahi harmonics!
                    (0.65, 1.0, 0.48, 0.24, 0.11, 0.22, 0.16)
                };
                let syahi = a1 * w.sin() * (-t / (d1 * self.tail_bloom)).exp()
                    + a2 * (2.0 * w).sin() * (-t / (d2 * self.tail_bloom)).exp()
                    + a3 * (3.0 * w).sin() * (-t / 0.11).exp()
                    + a4 * (4.0 * w).sin() * (-t / 0.075).exp()
                    + a5 * (5.0 * w).sin() * (-t / 0.045).exp();
                let (_, finger, _) = self.svf1.process(n, 3800.0 * vel_bright, 2.0);
                let tap = finger * (-t / 0.0045).exp() * (0.28 + 0.32 * p.punch);
                self.shaper.process((syahi * 0.58 + tap) * 1.08) * 0.84
            }
            Piece::Ghatam => {
                // South Indian baked clay pot (Helmholtz cavity resonance + belly-opening pitch glide!)
                let cavity_hz = (145.0 + 95.0 * (1.0 - (-t / 0.045).exp()) * (-t / 0.18).exp())
                    * tone_mul
                    * self.tuning_ratio;
                let clay_ring_hz = 780.0 * tone_mul * self.tuning_ratio;
                self.phase = (self.phase + cavity_hz / RATE).fract();
                self.phase2 = (self.phase2 + clay_ring_hz / RATE).fract();
                self.phase3 = (self.phase3 + (clay_ring_hz * 1.46) / RATE).fract();
                let helmholtz = (TAU * self.phase).sin() * (-t / (0.18 * self.tail_bloom)).exp();
                let clay = ((TAU * self.phase2).sin() * 0.45 + (TAU * self.phase3).sin() * 0.28)
                    * (-t / 0.055).exp();
                let (_, knock, _) = self.svf1.process(n, 2100.0 * vel_bright, 2.8);
                (helmholtz * 0.78 + clay * 0.48 + knock * (-t / 0.004).exp() * 0.42) * 0.84
            }
            Piece::Mridangam => {
                // Carnatic double-headed jackfruit-wood barrel drum (rich Thom bass + crisp Nam ring)
                let bass_hz = (116.0 + 48.0 * (-t / 0.018).exp()) * tone_mul * self.tuning_ratio;
                let top_hz = 294.0 * tone_mul * self.tuning_ratio;
                self.phase = (self.phase + bass_hz / RATE).fract();
                self.phase2 = (self.phase2 + top_hz / RATE).fract();
                let thom = ((TAU * self.phase).sin() + 0.35 * (TAU * 2.0 * self.phase).sin())
                    * (-t / (0.24 * self.tail_bloom)).exp();
                let nam = ((TAU * self.phase2).sin() + 0.55 * (TAU * 2.0 * self.phase2).sin())
                    * (-t / 0.12).exp();
                let (_, slap, _) = self.svf1.process(n, 2400.0 * vel_bright, 1.8);
                self.shaper
                    .process((thom * 0.85 + nam * 0.52 + slap * (-t / 0.006).exp() * 0.48) * 1.1)
                    * 0.84
            }
            Piece::Dhol => {
                // Booming folk double-skin Dhol (massive Dagga bass + crisp bamboo Chati crack!)
                let bass_hz = (68.0 + 92.0 * (-t / 0.025).exp()) * tone_mul.sqrt();
                let chati_hz = 248.0 * tone_mul;
                self.phase = (self.phase + bass_hz / RATE).fract();
                self.phase2 = (self.phase2 + chati_hz / RATE).fract();
                self.phase3 = (self.phase3 + (chati_hz * 1.62) / RATE).fract();
                let dagga = (TAU * self.phase).sin() * (-t / (0.34 * self.tail_bloom)).exp();
                let chati = ((TAU * self.phase2).sin() + 0.45 * (TAU * self.phase3).sin())
                    * (-t / 0.11).exp();
                let (_, stick, _) = self.svf1.process(n, 2950.0, 1.6);
                self.shaper.process(
                    (dagga * 1.1 + chati * 0.55 + stick * (-t / 0.008).exp() * 0.55) * 1.15,
                ) * 0.90
            }
            Piece::Kanjira => {
                // South Indian lizard-skin frame drum + shimmering metallic jingle burst
                let skin_hz = (158.0 + 75.0 * (-t / 0.022).exp()) * tone_mul;
                self.phase = (self.phase + skin_hz / RATE).fract();
                let skin = (TAU * self.phase).sin() * (-t / 0.12).exp();
                let ratios = [1840.0_f32, 2610.0, 3490.0, 4820.0, 6190.0, 7740.0];
                let mut jingle = 0.0f32;
                for (ph, &f) in self.metal_phases.iter_mut().zip(&ratios) {
                    *ph = (*ph + (f * tone_mul) / RATE).fract();
                    jingle += (TAU * *ph).sin();
                }
                let (_, _, jing_hp) = self.svf1.process(jingle * 0.12 + n * 0.25, 4800.0, 1.1);
                (skin * 0.72 + jing_hp * (-t / (0.14 * self.tail_bloom)).exp() * 0.55) * 0.80
            }
            Piece::Ghungroo => {
                // Shimmering Indian temple brass ankle bells & Manjira hand cymbals
                let ratios = [2340.0_f32, 3180.0, 4690.0, 5810.0, 7420.0, 9380.0];
                let mut bells = 0.0f32;
                for (i, (ph, &f)) in self.metal_phases.iter_mut().zip(&ratios).enumerate() {
                    let decay = 0.26 / (1.0 + 0.22 * i as f32);
                    bells += ring_mode(ph, f * tone_mul) * (-t / (decay * self.tail_bloom)).exp();
                }
                let (_, _, shimmer) = self.svf1.process(n, 6400.0, 0.9);
                (bells * 0.26 + shimmer * (-t / 0.045).exp() * 0.22) * 0.76
            }
            // --- STANDARD WESTERN STUDIO PERCUSSION (Brush, Pedal Hat, Ride Bell, Tambourine, Splash, Cowbell, Shaker) ---
            Piece::BrushSnare => {
                // Silky jazz/indie wire brush swish + warm muted wood shell
                let hz = 186.0 * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                let shell = (TAU * self.phase).sin() * (-t / 0.075).exp() * 0.32;
                let swish_env = (1.0 - (-t / 0.014).exp()) * (-t / (0.11 * self.tail_bloom)).exp();
                let (_, swish, _) = self.svf1.process(n, 4800.0 * tone_mul * vel_bright, 0.7);
                (shell + swish * swish_env * (0.75 + 0.4 * p.snare_wire)) * 0.72
            }
            Piece::PedalHat => {
                // Crisp foot-closed hi-hat chick
                let (_, _, chick) = self.svf1.process(n, 6800.0 * tone_mul, 1.3);
                let (_, clink, _) = self.svf2.process(n, 2900.0 * tone_mul, 3.2);
                (chick * 0.75 + clink * 0.35) * (-t / 0.024).exp() * 0.62
            }
            Piece::RideBell => {
                // Clear studio bronze ride bell ping (classic rock/jazz shimmer)
                let f1 = 2380.0 * tone_mul;
                let f2 = 3610.0 * tone_mul;
                let f3 = 5240.0 * tone_mul;
                self.phase = (self.phase + f1 / RATE).fract();
                self.phase2 = (self.phase2 + f2 / RATE).fract();
                self.phase3 = (self.phase3 + f3 / RATE).fract();
                let bell = (TAU * self.phase).sin() * (-t / (0.38 * self.tail_bloom)).exp()
                    + 0.62 * (TAU * self.phase2).sin() * (-t / 0.24).exp()
                    + 0.35 * (TAU * self.phase3).sin() * (-t / 0.14).exp();
                let (_, ping, _) = self.svf1.process(n, 4400.0, 2.5);
                (bell * 0.52 + ping * (-t / 0.006).exp() * 0.32) * 0.74
            }
            Piece::Tambourine => {
                // Bright studio tambourine double-jingle shake
                let ratios = [3120.0_f32, 4390.0, 5880.0, 7420.0, 8950.0, 10840.0];
                let mut jingle = 0.0f32;
                for (ph, &f) in self.metal_phases.iter_mut().zip(&ratios) {
                    *ph = (*ph + (f * tone_mul) / RATE).fract();
                    jingle += (TAU * *ph).sin();
                }
                let env = (-t / 0.025).exp() * 0.55
                    + (-(t - 0.028).max(0.0) / (0.11 * self.tail_bloom)).exp() * 0.85;
                let (_, _, air) =
                    self.svf1
                        .process(jingle * 0.14 + n * 0.42, 6200.0 * tone_mul, 0.85);
                air * env * 0.68
            }
            Piece::Splash => {
                // Fast explosive western splash cymbal
                let modes = [4199., 5369., 6907., 8819., 10859., 13709.];
                let metal = metal_modes(&mut self.metal_phases, modes, tone_mul);
                let (_, _, wash) =
                    self.svf1
                        .process(metal * 0.08 + n * 0.52, 5400.0 * tone_mul, 0.75);
                wash * (-t / (0.20 * self.tail_bloom)).exp() * 0.58
            }
            Piece::Cowbell => {
                // The two 808 pitches and their first odd overtones give a hollow ring.
                let a = ring_mode(&mut self.phase, 545.0 * tone_mul);
                let b = ring_mode(&mut self.phase2, 815.0 * tone_mul);
                let overtone = |x: f32| x * (3.0 - 4.0 * x * x);
                let body = (a + 0.88 * b + (overtone(a) + 0.88 * overtone(b)) / 3.0)
                    * (2.0 / std::f32::consts::PI);
                let (_, bp, _) = self.svf1.process(body, 920.0 * tone_mul, 1.9);
                let env = 0.45 * (-t / 0.018).exp() + 0.55 * (-t / (0.12 * self.tail_bloom)).exp();
                bp * env * 0.74
            }
            Piece::Shaker => {
                // Crisp tight studio 16th-note shaker / cabasa
                let env = (1.0 - (-t / 0.012).exp()) * (-t / 0.032).exp();
                let (_, sh, _) = self.svf1.process(n, 7800.0 * tone_mul * vel_bright, 1.2);
                sh * env * 0.62
            }
            // --- NEVER-EXISTED OTHERWORLDLY PERCUSSION SHOTS ("Sounds from another universe", MIDI 68..73) ---
            Piece::LiquidMercuryDrop => {
                // Inverted-gravity liquid metal drop: implodes down then ricochets upward into crystalline chord!
                let curve = if t < 0.055 {
                    520.0 - 380.0 * (t / 0.055)
                } else {
                    140.0 + 780.0 * (1.0 - (-(t - 0.055) / 0.14).exp())
                };
                let hz = curve * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.498) / RATE).fract();
                self.phase3 = (self.phase3 + (hz * 2.245) / RATE).fract();
                let drop = (TAU * self.phase).sin()
                    + 0.42 * (TAU * self.phase2).sin() * (t / 0.12).min(1.0)
                    + 0.25 * (TAU * self.phase3).sin() * (t / 0.18).min(1.0);
                self.shaper
                    .process(drop * (-t / (0.24 * self.tail_bloom)).exp() * 1.15)
                    * 0.76
            }
            Piece::GlassImplosion => {
                // Vacuum reverse-suck collapsing into a sudden razor-clean obsidian crystal snap!
                let snap_t = if p.style == KitStyle::MetaalEnGlas {
                    0.
                } else {
                    0.085
                };
                if t < snap_t {
                    let ramp = (t / snap_t).powi(3);
                    let (_, air, _) = self.svf1.process(n, 1600.0 + 5200.0 * ramp, 2.2);
                    air * ramp * 0.58
                } else {
                    let dt = t - snap_t;
                    let hz = 1940.0 * tone_mul;
                    self.phase = (self.phase + hz / RATE).fract();
                    self.phase2 = (self.phase2 + (hz * 1.618) / RATE).fract();
                    let crystal = ((TAU * self.phase).sin() + 0.72 * (TAU * self.phase2).sin())
                        * (-dt
                            / (if p.style == KitStyle::MetaalEnGlas {
                                0.043
                            } else {
                                0.14
                            } * self.tail_bloom))
                            .exp();
                    let (_, crack, _) = self.svf2.process(n, 4600.0, 1.5);
                    self.shaper
                        .process((crystal * 0.85 + crack * (-dt / 0.004).exp() * 0.75) * 1.2)
                        * 0.86
                }
            }
            Piece::NeuralCymbalFold => {
                // Inharmonic shimmer folded through nonlinear ADAA into a ghostly vocal choir formant!
                let ratios = [291.0_f32, 419.0, 607.0, 853.0, 1193.0, 1601.0];
                let mut metal = 0.0f32;
                for (ph, &f) in self.metal_phases.iter_mut().zip(&ratios) {
                    *ph = (*ph + (f * tone_mul) / RATE).fract();
                    metal += (TAU * *ph).sin();
                }
                let folded = self
                    .shaper
                    .process((metal * 0.32 + n * 0.18) * (1.8 + 2.4 * (-t / 0.35).exp()));
                let f_sweep = 650.0 + 1850.0 * (1.0 - (-t / 0.45).exp());
                let (_, formant, _) = self.svf1.process(folded, f_sweep * tone_mul, 4.2);
                let (_, _, air) = self.svf2.process(metal * 0.12 + n * 0.3, 5800.0, 0.8);
                (formant * 0.78 + air * 0.30) * (-t / (0.48 * self.tail_bloom)).exp() * 0.78
            }
            Piece::SubQuakePulse => {
                // Tectonic 38 Hz sub-seismic pulse + phase-drifting wooden fracture crackles!
                let hz = (38.0 + 62.0 * (-t / 0.045).exp()) * tone_mul.sqrt();
                self.phase = (self.phase + hz / RATE).fract();
                let tremor = 1.0 + 0.25 * (TAU * 11.5 * t).sin() * (-t / 0.35).exp();
                let sub = (TAU * self.phase).sin() * tremor * (-t / (0.44 * self.tail_bloom)).exp();
                let crackle_gate = if (t * 43.0).fract() < 0.08 { 1.0 } else { 0.0 };
                let (_, wood, _) = self.svf1.process(n, 1450.0, 3.0);
                self.shaper
                    .process((sub * 1.2 + wood * crackle_gate * (-t / 0.28).exp() * 0.55) * 1.1)
                    * 0.92
            }
            Piece::QuantumRimFracture => {
                // Accelerating 5-bounce micro-stutter crossing 24 Hz into a brief harmonic shimmer!
                let period = (0.068 * (-t * 5.2).exp()).max(0.011);
                let pulse = (-(t % period) / (period * 0.35)).exp();
                let hz = (480.0 + 640.0 * (t / 0.32).min(1.0)) * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 2.13) / RATE).fract();
                let body = ((TAU * self.phase).sin() + 0.55 * (TAU * self.phase2).sin()) * pulse;
                let (_, snap, _) = self.svf1.process(n, 3400.0, 2.0);
                (body * 0.72 + snap * pulse * 0.38) * (-t / (0.18 * self.tail_bloom)).exp() * 0.80
            }
            Piece::BreathGongHalo => {
                // Organic bamboo breath-jet igniting a suspended singing-bowl / temple-gong overtone ring!
                let hz = 220.0 * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 2.756) / RATE).fract();
                self.phase3 = (self.phase3 + (hz * 4.07) / RATE).fract();
                let bloom = (1.0 - (-t / 0.065).exp()) * (-t / (0.78 * self.tail_bloom)).exp();
                let bowl = (TAU * self.phase).sin()
                    + 0.48 * (TAU * self.phase2).sin() * (-t / 0.52).exp()
                    + 0.26 * (TAU * self.phase3).sin() * (-t / 0.34).exp();
                let (_, breath, _) = self.svf1.process(n, 1650.0 * tone_mul, 2.1);
                let jet = breath * (-t / 0.085).exp() * 0.45;
                (bowl * bloom * 0.62 + jet) * 0.80
            }
        };

        // Layer 2: Living Neural-Organic Body Morph (subtle nonlinear warmth + resonant harmonic bloom
        // modulated by our 6-neuron reservoir so consecutive hits radically breathe & evolve!)
        let morph_amt = if p.style == KitStyle::NeuralRitual {
            (0.45 + 0.55 * p.neural_morph).clamp(0.0, 1.0)
        } else {
            p.neural_morph.clamp(0.0, 1.0)
        };
        if morph_amt > 0.01 && self.neural_drive > 0.01 {
            let k = 1.0 + 2.4 * morph_amt * self.neural_drive;
            let sat =
                self.morph_shaper.process(sig * k) / (1.0 + 0.45 * morph_amt * self.neural_drive);
            sig = sig * (1.0 - 0.55 * morph_amt) + sat * (0.55 * morph_amt);
        }

        // Smooth 8 ms linear end-of-voice fade prevents truncation clicks on sub-bass drums & hi-hat chokes!
        let end_fade = ((self.duration_s - t) / 0.008).clamp(0.0, 1.0);
        let out = sig * self.velocity * end_fade;
        let mut frame = [
            out * (1.0 - self.pan.max(0.0)),
            out * (1.0 + self.pan.min(0.0)),
        ];
        if self.cut_left != 0 {
            let old = self.cut_left as f32 / STEAL_JOIN as f32;
            self.cut_left -= 1;
            for (sample, cut) in frame.iter_mut().zip(self.cut) {
                *sample = *sample * (1.0 - old) + cut * old;
            }
        }
        self.last = frame;
        frame
    }
}

#[inline]
fn ring_mode(phase: &mut f32, hz: f32) -> f32 {
    *phase = (*phase + hz / RATE).fract();
    (TAU * *phase).sin()
}

fn metal_modes(phases: &mut [f32; 6], modes: [f32; 6], tone: f32) -> f32 {
    // At the brightest supported tone all six partials stay below Nyquist.
    phases
        .iter_mut()
        .zip(modes)
        .map(|(phase, hz)| ring_mode(phase, hz * tone))
        .sum()
}

/// 4-tap prime-length cross-diffused stereo Studio/Temple Early-Reflection Room.
struct KitRoom {
    taps: [Vec<f32>; 4],
    heads: [usize; 4],
    lp: [f32; 4],
}

impl KitRoom {
    fn new() -> Self {
        Self {
            // Prime lengths (18.9 ms, 27.2 ms, 37.3 ms, 48.1 ms @ 48 kHz) -> lush non-metallic room
            taps: [
                vec![0.0; 907],
                vec![0.0; 1307],
                vec![0.0; 1789],
                vec![0.0; 2311],
            ],
            heads: [0; 4],
            lp: [0.0; 4],
        }
    }

    #[inline]
    fn process(&mut self, input: Frame, amount: f32) -> Frame {
        if amount <= 0.001 {
            return input;
        }
        let mut r = [0.0f32; 4];
        for (i, slot) in r.iter_mut().enumerate() {
            *slot = self.taps[i][self.heads[i]];
        }
        // Hadamard 4x4 orthogonal feedback mixing matrix (unitary, dense, zero metallic ringing!)
        let a = r[0] + r[1];
        let b = r[0] - r[1];
        let c = r[2] + r[3];
        let d = r[2] - r[3];
        let mixed = [0.5 * (a + c), 0.5 * (b + d), 0.5 * (a - c), 0.5 * (b - d)];
        let fb = 0.28 + 0.36 * amount;
        let in_vec = [
            input[0] * 0.45,
            input[1] * 0.45,
            input[0] * 0.35,
            -input[1] * 0.35,
        ];
        for i in 0..4 {
            self.lp[i] = zap(self.lp[i] + 0.30 * (mixed[i] - self.lp[i]));
            self.taps[i][self.heads[i]] = zap(in_vec[i] + self.lp[i] * fb);
            self.heads[i] += 1;
            if self.heads[i] == self.taps[i].len() {
                self.heads[i] = 0;
            }
        }
        let wet = amount * 0.34;
        [
            input[0] + (r[0] + 0.65 * r[2]) * wet,
            input[1] + (r[1] + 0.65 * r[3]) * wet,
        ]
    }
}

pub struct KitEngine {
    voices: Vec<HitVoice>,
    room: KitRoom,
    reservoir: NeuralPercReservoir,
    bus_glue: [AdAaTanh; 2],
    last_style: KitStyle,
    last_piece: Piece,
    last_morph: f32,
}

impl KitEngine {
    pub(crate) const VOICES: usize = 20;

    pub(crate) fn geometry(&self) -> [f32; 7] {
        let mut state = [0.0; 7];
        state[..6].copy_from_slice(&self.reservoir.state.map(|v| 0.5 + 0.5 * v));
        state[6] = self.last_piece as usize as f32 / Piece::BreathGongHalo as usize as f32;
        state
    }

    pub(crate) fn clear(&mut self) {
        for voice in &mut self.voices {
            *voice = HitVoice::new(voice.rng);
        }
        for tap in &mut self.room.taps {
            tap.fill(0.0);
        }
        self.room.heads = [0; 4];
        self.room.lp = [0.0; 4];
        self.reservoir = NeuralPercReservoir::new();
        self.bus_glue = Default::default();
    }

    pub fn new() -> Self {
        Self {
            voices: (0..Self::VOICES)
                .map(|i| HitVoice::new(0xD201_5511_u32.wrapping_add(i as u32 * 4099)))
                .collect(),
            room: KitRoom::new(),
            reservoir: NeuralPercReservoir::new(),
            bus_glue: [AdAaTanh::default(); 2],
            last_style: KitStyle::MidwestEmo,
            last_piece: Piece::Kick,
            last_morph: 0.25,
        }
    }

    pub fn note_on_with_style(&mut self, pitch: u8, velocity: f32, style: KitStyle) {
        self.note_on_with_tuning(pitch, 0.0, velocity, style);
    }

    pub(crate) fn note_on_with_tuning(
        &mut self,
        pitch: u8,
        cents: f32,
        velocity: f32,
        style: KitStyle,
    ) {
        let velocity = if velocity.is_finite() {
            velocity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if velocity <= 0.0 {
            return;
        }
        self.last_style = style;
        let piece = map_piece(pitch, style);
        self.last_piece = piece;
        if matches!(piece, Piece::ClosedHat | Piece::PedalHat) {
            for v in &mut self.voices {
                if v.active && v.piece == Piece::OpenHat {
                    let choke = style.hip_hop().map_or(0.015, |kit| kit.choke_s);
                    v.duration_s = (v.age_s + choke).min(v.duration_s);
                }
            }
        }
        let idx = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| a.age_s.total_cmp(&b.age_s))
                    .map_or(0, |(i, _)| i)
            });
        let eff_morph = if style == KitStyle::NeuralRitual {
            self.last_morph.max(0.55)
        } else {
            self.last_morph
        };
        let neural = self.reservoir.excite(piece as usize, velocity, eff_morph);
        let voice = &mut self.voices[idx];
        voice.trigger(piece, velocity, style, neural);
        voice.tuning_ratio = if cents == 0.0 || !cents.is_finite() {
            1.0
        } else {
            2.0_f32.powf(cents.clamp(-2400.0, 2400.0) / 1200.0)
        };
    }

    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        self.note_on_with_tuning(pitch, cents, velocity, self.last_style);
    }

    pub fn note_off(&mut self, _pitch: u8) {}

    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }

    pub fn render_frame(&mut self, params: &KitParams) -> Frame {
        self.last_style = params.style;
        self.last_morph = params.neural_morph;
        let modern = params.style.hip_hop().is_some();
        let mut room_input = [0.; 2];
        let mut dry = [0.; 2];
        for v in &mut self.voices {
            let frame = v.render(params);
            let bus = if modern && v.piece.dry_in_hip_hop() {
                &mut dry
            } else {
                &mut room_input
            };
            bus[0] += frame[0];
            bus[1] += frame[1];
        }
        let room = self.room.process(room_input, params.room);
        let gain = 10.0_f32.powf(params.gain_db / 20.0);
        // Parallel studio drum-bus tape/neural glue (zero aliasing via ADAA, warm chest punch!)
        let drive = 1.15 + 0.65 * params.punch.clamp(0.0, 1.0);
        let glue_mix = 0.25 + 0.22 * params.punch.clamp(0.0, 1.0);
        std::array::from_fn(|c| {
            let x = (dry[c] + room[c]) * gain;
            let sat = self.bus_glue[c].process(x * drive) / (drive * 0.88);
            zap(drum_clip(
                x * (1.0 - glue_mix) + sat * glue_mix,
                params.clip,
            ))
        })
    }
}

impl Default for KitEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dry_params() -> KitParams {
        KitParams {
            style: KitStyle::MidwestEmo,
            clip: 0.,
            punch: 0.5,
            tone: 0.,
            snare_wire: 0.5,
            room: 0.,
            taiko_depth: 0.5,
            neural_morph: 0.,
            gain_db: -12.,
        }
    }

    #[test]
    fn drum_pressure_preserves_linear_headroom_and_rounds_only_peaks() {
        for amount in [0., 0.4, 1.] {
            for x in [-0.66, -0.5, 0., 0.2, 0.66] {
                assert_eq!(drum_clip(x, amount), x);
            }
        }
        let mut previous = 0.;
        for i in 0..=512 {
            let x = i as f32 / 64.;
            let wet = drum_clip(x, 1.);
            assert_eq!(drum_clip(x, 0.), x);
            assert!(wet >= previous && wet < 1.);
            assert_eq!(drum_clip(-x, 1.), -wet);
            previous = wet;
        }
    }

    #[test]
    fn modern_kick_and_hats_stay_mono_and_dry_and_follow_roll_detuning() {
        for style in [
            KitStyle::Nacht808,
            KitStyle::FluisterGroove,
            KitStyle::MetaalEnGlas,
        ] {
            for pitch in [36, 42, 46] {
                let p = KitParams {
                    style,
                    room: 1.,
                    clip: 0.7,
                    ..dry_params()
                };
                let mut kit = KitEngine::new();
                let mut down = KitEngine::new();
                kit.note_on_with_tuning(pitch, 0., 1., style);
                down.note_on_with_tuning(pitch, -400., 1., style);
                let mut difference = 0.;
                for _ in 0..4000 {
                    let frame = kit.render_frame(&p);
                    assert_eq!(frame[0], frame[1]);
                    difference += (frame[0] - down.render_frame(&p)[0]).abs();
                }
                if pitch != 36 {
                    assert!(difference > 1., "inaudible pitch drop: {style:?}");
                }
            }
        }
    }

    #[test]
    fn stealing_the_oldest_of_twenty_ringing_subs_joins_without_a_step() {
        let params = dry_params();
        let mut kit = KitEngine::new();
        let mut last = [0.; 2];
        for i in 0..KitEngine::VOICES {
            kit.note_on_with_style(if i == 0 { 71 } else { 36 }, 0.8, params.style);
            for _ in 0..173 {
                last = kit.render_frame(&params);
            }
        }
        assert!(kit.voices.iter().all(|voice| voice.active));
        kit.note_on_with_style(71, 0.85, params.style);
        assert_eq!(kit.voices[0].age_s, 0.);
        let mut max_step = 0.0_f32;
        for _ in 0..96 {
            let next = kit.render_frame(&params);
            for (now, before) in next.into_iter().zip(last) {
                max_step = max_step.max((now - before).abs());
            }
            last = next;
        }
        assert!(max_step < 0.023, "steal step {max_step}");
    }

    #[test]
    fn cymbals_hats_and_bells_have_bright_attacks_and_finite_tails() {
        for pitch in [42, 44, 46, 49, 51, 53, 55, 56, 67] {
            let mut kit = KitEngine::new();
            let params = KitParams {
                tone: 1.,
                gain_db: 0.,
                ..dry_params()
            };
            kit.note_on_with_style(pitch, 1., params.style);
            let mut peak = 0.0_f32;
            let mut energy = 0.;
            for i in 0..(2.5 * RATE) as usize {
                let frame = kit.render_frame(&params);
                assert!(frame.iter().all(|x| x.is_finite() && x.abs() < 1.));
                if i < 2048 {
                    peak = peak.max(frame[0].abs());
                    energy += frame[0] * frame[0];
                } else if i > (2.4 * RATE) as usize {
                    assert_eq!(frame, [0.; 2]);
                }
            }
            assert!(
                peak > 0.06 && energy > 0.25,
                "metal {pitch}: {peak}, {energy}"
            );
        }
    }

    #[test]
    fn metal_energy_stays_in_its_modal_bands_at_high_tone() {
        use rustfft::{FftPlanner, num_complex::Complex32};

        let params = KitParams {
            tone: 1.,
            ..dry_params()
        };
        let n = 4096;
        let fft = FftPlanner::new().plan_fft_forward(n);
        let tone = 2.0_f32.powf(0.45);
        let cases: [(Piece, &str, &[f32]); 7] = [
            (
                Piece::ClosedHat,
                "closed hat",
                &[4032., 5291., 7023., 8657., 10730., 13280.],
            ),
            (
                Piece::OpenHat,
                "open hat",
                &[4032., 5291., 7023., 8657., 10730., 13280.],
            ),
            (
                Piece::Crash,
                "crash",
                &[2791., 4073., 5629., 7463., 9811., 12251.],
            ),
            (
                Piece::Ride,
                "ride",
                &[3611., 4877., 6491., 8179., 10583., 12983.],
            ),
            (
                Piece::Splash,
                "splash",
                &[4199., 5369., 6907., 8819., 10859., 13709.],
            ),
            (Piece::Cowbell, "cowbell", &[545., 815., 1635., 2445.]),
            (
                Piece::Ghungroo,
                "ghungroo",
                &[2340., 3180., 4690., 5810., 7420., 9380.],
            ),
        ];
        for (piece, name, modes) in cases {
            let mut voice = HitVoice::new(1);
            voice.trigger(piece, 1., params.style, (1., 0., 0., 1.));
            // Hold the noise generator at DC to measure the metal oscillators alone.
            voice.rng = 0;
            let mut bins: Vec<_> = (0..n)
                .map(|i| {
                    let window = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
                    Complex32::from(window * voice.render(&params)[0])
                })
                .collect();
            fft.process(&mut bins);
            let mut modal = 0.;
            let mut other = 0.;
            for (i, bin) in bins[..n / 2].iter().enumerate() {
                let hz = i as f32 * RATE / n as f32;
                if modes.iter().any(|mode| (hz - tone * mode).abs() < 50.) {
                    modal += bin.norm_sqr();
                } else {
                    other += bin.norm_sqr();
                }
            }
            assert!(
                modal > 1. && other < modal * 0.0001,
                "{name}: {modal} modal, {other} elsewhere"
            );
        }
    }

    #[test]
    fn closed_hat_chokes_the_open_hat_without_truncating_it() {
        let params = dry_params();
        let mut kit = KitEngine::new();
        kit.note_on_with_style(46, 1., params.style);
        for _ in 0..2400 {
            kit.render_frame(&params);
        }
        let age = kit.voices[0].age_s;
        kit.note_on_with_style(42, 1., params.style);
        assert!((kit.voices[0].duration_s - age - 0.015).abs() < 1e-6);
        for _ in 0..480 {
            kit.render_frame(&params);
        }
        assert!(kit.voices[0].active);
        for _ in 0..288 {
            kit.render_frame(&params);
        }
        assert!(!kit.voices[0].active);
        assert!(kit.voices[1].active);
    }

    #[test]
    fn indian_sacred_and_neural_ritual_kits_evolve_organically_with_finite_audio() {
        let mut kit = KitEngine::new();
        let params = KitParams {
            style: KitStyle::IndianSacred,
            clip: 0.,
            punch: 0.72,
            tone: 0.05,
            snare_wire: 0.5,
            room: 0.35,
            taiko_depth: 0.7,
            neural_morph: 0.68,
            gain_db: 0.0,
        };
        // Trigger Indian (58..67), Western (40,44,53..57) & Alien never-existed shots (68..73)!
        let mut hit_energies = Vec::new();
        for &pitch in &[
            40u8, 44, 53, 54, 55, 56, 57, 58, 60, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73,
        ] {
            kit.note_on_with_style(pitch, 0.85, KitStyle::MidwestEmo);
            let mut sq = 0.0f64;
            for _ in 0..6400 {
                let f = kit.render_frame(&params);
                assert!(f[0].is_finite() && f[1].is_finite());
                sq += f64::from(f[0]) * f64::from(f[0]) + f64::from(f[1]) * f64::from(f[1]);
            }
            let rms = (sq / 12800.0).sqrt();
            assert!(rms > 0.008, "Percussion piece {pitch} too quiet: {rms}");
            hit_energies.push(rms);
        }

        // Verify NeuralRitual reservoir evolves consecutive identical strikes organically!
        let mut neural_kit = KitEngine::new();
        let np = KitParams {
            style: KitStyle::NeuralRitual,
            neural_morph: 0.85,
            ..params
        };
        let render_hit = |k: &mut KitEngine| -> Vec<f32> {
            k.note_on_with_style(60, 0.82, KitStyle::NeuralRitual);
            (0..2400).map(|_| k.render_frame(&np)[0]).collect()
        };
        let h1 = render_hit(&mut neural_kit);
        let h2 = render_hit(&mut neural_kit);
        let diff: f32 = h1.iter().zip(&h2).map(|(a, b)| (a - b).abs()).sum();
        assert!(
            diff > 1.0,
            "NeuralRitual hits should evolve organically rather than repeating identically (diff={diff})"
        );

        // Verify Dhol (65) and TaikoDeep (74) render smoothly without phase-wrap spikes
        for &pitch in &[65u8, 74u8] {
            let mut k = KitEngine::new();
            let tp = KitParams {
                style: KitStyle::IndianSacred,
                room: 0.0,
                neural_morph: 0.0,
                taiko_depth: 1.0,
                ..params
            };
            k.note_on_with_style(pitch, 0.85, KitStyle::IndianSacred);
            let wave: Vec<f32> = (0..8_000).map(|_| k.render_frame(&tp)[0]).collect();
            assert!(wave.iter().all(|v| v.is_finite()));
            // After initial 35 ms stick transient, per-sample delta must stay smooth (no phase-wrap jump!)
            let max_tail_step = wave[1680..]
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max);
            assert!(
                max_tail_step < 0.16,
                "pitch {pitch} had phase-wrap discontinuity in tail: max_step={max_tail_step}"
            );
        }

        // Verify extreme neural_morph=1.0 never cross-contaminates ADAA state or stalls drum decay
        let mut morph_kit = KitEngine::new();
        let mp = KitParams {
            style: KitStyle::NeuralRitual,
            neural_morph: 1.0,
            room: 0.0,
            ..params
        };
        for &pitch in &[36u8, 41, 45, 48, 38, 58, 36, 58] {
            while morph_kit.sounding() {
                let _ = morph_kit.render_frame(&mp);
            }
            morph_kit.note_on_with_style(pitch, 0.92, KitStyle::NeuralRitual);
            let mut early_rms = 0.0f32;
            let mut late_rms = 0.0f32;
            for i in 0..24_000 {
                let s = morph_kit.render_frame(&mp)[0];
                assert!(s.is_finite());
                if (200..2200).contains(&i) {
                    early_rms += s * s;
                } else if (20_000..22_000).contains(&i) {
                    late_rms += s * s;
                }
            }
            assert!(
                late_rms < early_rms * 0.20,
                "pitch {pitch} at neural_morph=1.0 failed to decay cleanly (late={late_rms:.5} vs early={early_rms:.5})"
            );
        }
    }
}
