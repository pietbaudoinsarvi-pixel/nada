//! Built-in multi-world drum & ethnic percussion kit for Nada Shesha.
//!
//! Works immediately out of the box (no external WAV pads required) across three styles:
//! - `midwest_emo`: warm acoustic indie/emo maple kit (kick, wire snare, hats, toms, ride/crash)
//! - `imagine_lovers`: punchy progressive trance / Nordic synth-pop kit (4-on-the-floor kick, clap-snare, 16th hats)
//! - `naruto_taiko`: thunderous O-Daiko, tight Shime-Daiko, Hyoshigi wood clacks + acoustic backing
//!
//! Standard GM MIDI drum pitches plus dedicated ethnic slots (50 = Deep O-Daiko,
//! 52 = High Shime-Daiko, 56 = Hyoshigi wood clacks) available in every style.

use super::Svf;
use crate::Frame;
use crate::dsp::zap;
use std::f32::consts::TAU;

const RATE: f32 = crate::SAMPLE_RATE as f32;
const VOICES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitStyle {
    MidwestEmo,
    ImagineLovers,
    NarutoTaiko,
}

#[derive(Clone, Copy, Debug)]
pub struct KitParams {
    pub style: KitStyle,
    pub punch: f32,
    pub tone: f32,
    pub snare_wire: f32,
    pub room: f32,
    pub taiko_depth: f32,
    pub gain_db: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Piece {
    Kick,
    Snare,
    Rim,
    Clap,
    ClosedHat,
    OpenHat,
    TomLow,
    TomMid,
    TomHigh,
    Crash,
    Ride,
    TaikoDeep,
    TaikoHigh,
    Hyoshigi,
}

fn map_piece(pitch: u8) -> Piece {
    match pitch {
        35 | 36 => Piece::Kick,
        37 => Piece::Rim,
        38 | 40 => Piece::Snare,
        39 => Piece::Clap,
        42 | 44 => Piece::ClosedHat,
        46 => Piece::OpenHat,
        41 | 43 => Piece::TomLow,
        45 | 47 => Piece::TomMid,
        48 => Piece::TomHigh,
        49 | 55 | 57 => Piece::Crash,
        51 | 53 | 59 => Piece::Ride,
        50 => Piece::TaikoDeep,
        52 | 54 => Piece::TaikoHigh,
        56 => Piece::Hyoshigi,
        _ if pitch < 40 => Piece::Kick,
        _ if pitch < 48 => Piece::Snare,
        _ => Piece::Ride,
    }
}

struct HitVoice {
    active: bool,
    piece: Piece,
    age_s: f32,
    duration_s: f32,
    velocity: f32,
    pan: f32,
    phase: f32,
    phase2: f32,
    metal_phases: [f32; 6],
    rng: u32,
    svf1: Svf,
    svf2: Svf,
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
            phase: 0.0,
            phase2: 0.0,
            metal_phases: [0.0; 6],
            rng: seed.max(1),
            svf1: Svf::default(),
            svf2: Svf::default(),
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        2.0 * (self.rng as f32 / u32::MAX as f32) - 1.0
    }

    fn trigger(&mut self, piece: Piece, velocity: f32, style: KitStyle) {
        self.active = true;
        self.piece = piece;
        self.age_s = 0.0;
        self.velocity = velocity.clamp(0.04, 1.0);
        self.phase = 0.0;
        self.phase2 = 0.0;
        self.metal_phases = [0.0; 6];
        self.svf1.reset();
        self.svf2.reset();
        self.pan = match piece {
            Piece::Kick | Piece::TaikoDeep => 0.0,
            Piece::Snare | Piece::Clap => 0.04,
            Piece::Rim => -0.18,
            Piece::ClosedHat | Piece::OpenHat => -0.28,
            Piece::TomHigh => -0.24,
            Piece::TomMid => 0.14,
            Piece::TomLow => 0.36,
            Piece::Crash => -0.42,
            Piece::Ride => 0.38,
            Piece::TaikoHigh => -0.22,
            Piece::Hyoshigi => 0.28,
        };
        self.duration_s = match piece {
            Piece::Kick => match style {
                KitStyle::ImagineLovers => 0.36,
                KitStyle::MidwestEmo => 0.32,
                KitStyle::NarutoTaiko => 0.65,
            },
            Piece::Snare => 0.34,
            Piece::Rim => 0.14,
            Piece::Clap => 0.28,
            Piece::ClosedHat => 0.09,
            Piece::OpenHat => 0.42,
            Piece::TomLow => 0.55,
            Piece::TomMid => 0.44,
            Piece::TomHigh => 0.35,
            Piece::Crash => 1.8,
            Piece::Ride => 1.1,
            Piece::TaikoDeep => 1.35,
            Piece::TaikoHigh => 0.48,
            Piece::Hyoshigi => 0.22,
        };
    }

    #[inline]
    fn render(&mut self, p: &KitParams) -> Frame {
        if !self.active {
            return [0.0; 2];
        }
        let t = self.age_s;
        self.age_s += 1.0 / RATE;
        if t >= self.duration_s {
            self.active = false;
            return [0.0; 2];
        }

        let tone_mul = 2.0_f32.powf(p.tone * 0.45);
        let n = self.noise();
        let sig = match self.piece {
            Piece::Kick => {
                let (f_start, f_end, sweep_ms, decay_s, click_amt) = match p.style {
                    KitStyle::MidwestEmo => (175.0, 52.0, 0.022, 0.18, 0.26),
                    KitStyle::ImagineLovers => (240.0, 46.0, 0.018, 0.22, 0.38),
                    KitStyle::NarutoTaiko => (140.0, 44.0, 0.032, 0.42, 0.22),
                };
                let hz = (f_end + (f_start - f_end) * (-t / sweep_ms).exp()) * tone_mul.sqrt();
                self.phase = (self.phase + hz / RATE).fract();
                let body = (TAU * self.phase).sin() * (-t / decay_s).exp();
                let beater = self.svf1.filter([n, n], 2800.0 * f64::from(tone_mul), 1.4, 2)[0]
                    * (-t / 0.0045).exp()
                    * click_amt
                    * (0.4 + p.punch);
                ((body * (1.1 + 0.55 * p.punch) + beater) * 1.15).tanh() * 0.92
            }
            Piece::Snare => {
                let (shell_hz, decay_s, wire_decay) = match p.style {
                    KitStyle::MidwestEmo => (195.0, 0.11, 0.17),
                    KitStyle::ImagineLovers => (220.0, 0.09, 0.19),
                    KitStyle::NarutoTaiko => (175.0, 0.14, 0.16),
                };
                let hz = (shell_hz + 140.0 * (-t / 0.008).exp()) * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.58) / RATE).fract();
                let shell = ((TAU * self.phase).sin() + 0.35 * (TAU * self.phase2).sin())
                    * (-t / decay_s).exp()
                    * 0.58;
                let wire = self.svf1.filter([n, n], 3400.0 * f64::from(tone_mul), 0.9, 1)[0]
                    * (-t / wire_decay).exp()
                    * (0.45 + 0.65 * p.snare_wire);
                let crack = self.svf2.filter([n, n], 1900.0, 1.6, 2)[0]
                    * (-t / 0.006).exp()
                    * (0.45 + 0.5 * p.punch);
                ((shell + wire + crack) * 1.2).tanh() * 0.78
            }
            Piece::Rim => {
                let hz = 420.0 * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 2.38) / RATE).fract();
                let wood = ((TAU * self.phase).sin() + 0.6 * (TAU * self.phase2).sin())
                    * (-t / 0.025).exp();
                let tick = self.svf1.filter([n, n], 3200.0, 2.2, 2)[0] * (-t / 0.004).exp();
                (wood * 0.65 + tick * 0.55) * 0.75
            }
            Piece::Clap => {
                // Classic triple micro-burst handclap + airy tail (Lovers / Imagine).
                let burst = if t < 0.011 {
                    (-t / 0.004).exp()
                } else if t < 0.022 {
                    (-(t - 0.011) / 0.004).exp()
                } else if t < 0.033 {
                    (-(t - 0.022) / 0.005).exp()
                } else {
                    (-(t - 0.033) / 0.095).exp() * 0.85
                };
                let band = self.svf1.filter([n, n], 1450.0 * f64::from(tone_mul), 1.3, 2)[0];
                let air = self.svf2.filter([n, n], 4600.0, 0.8, 1)[0] * 0.45 * p.snare_wire;
                (band * 1.35 + air) * burst * 0.68
            }
            Piece::ClosedHat | Piece::OpenHat => {
                let ratios = [205.3_f32, 304.4, 369.6, 522.7, 540.0, 800.0];
                let mut metal = 0.0f32;
                for (ph, &f) in self.metal_phases.iter_mut().zip(&ratios) {
                    *ph = (*ph + (f * tone_mul * 1.8) / RATE).fract();
                    metal += if *ph < 0.5 { 1.0 } else { -1.0 };
                }
                metal *= 0.16;
                let mix = metal * 0.55 + n * 0.45;
                let hp = self.svf1.filter([mix, mix], 7400.0 * f64::from(tone_mul), 0.9, 1)[0];
                let decay = if self.piece == Piece::ClosedHat {
                    match p.style {
                        KitStyle::ImagineLovers => 0.026,
                        _ => 0.036,
                    }
                } else {
                    0.22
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
                let skin = (TAU * self.phase).sin() * (-t / dec).exp();
                let stick = self.svf1.filter([n, n], 1800.0, 1.5, 2)[0] * (-t / 0.005).exp() * 0.35;
                (skin * 0.95 + stick).tanh() * 0.78
            }
            Piece::Crash | Piece::Ride => {
                let ratios = [263.0_f32, 389.0, 511.0, 743.0, 919.0, 1187.0];
                let mut metal = 0.0f32;
                for (ph, &f) in self.metal_phases.iter_mut().zip(&ratios) {
                    *ph = (*ph + (f * tone_mul * 1.55) / RATE).fract();
                    metal += if *ph < 0.5 { 1.0 } else { -1.0 };
                }
                let src = metal * 0.11 + n * 0.48;
                let (cut, dec, ping_hz) = if self.piece == Piece::Crash {
                    (4600.0, 0.72, 3200.0)
                } else {
                    (6200.0, 0.42, 4100.0)
                };
                let wash = self.svf1.filter([src, src], cut * f64::from(tone_mul), 0.75, 1)[0];
                let ping = self.svf2.filter([src, src], ping_hz * f64::from(tone_mul), 4.5, 2)[0]
                    * (-t / 0.08).exp()
                    * 0.45;
                (wash * (-t / dec).exp() + ping) * 0.46
            }
            Piece::TaikoDeep => {
                // Massive Naruto O-Daiko: thunderous low pitch drop + wooden rim crack + skin bloom.
                let depth_mul = 0.78 + 0.45 * p.taiko_depth;
                let f_end = 48.0 * (1.12 - 0.25 * p.taiko_depth) * tone_mul.sqrt();
                let hz = f_end + 85.0 * (-t / 0.036).exp();
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.59) / RATE).fract();
                let boom = ((TAU * self.phase).sin() + 0.32 * (TAU * self.phase2).sin())
                    * (-t / (0.48 * depth_mul)).exp();
                let sub = (TAU * self.phase * 0.5).sin() * (-t / 0.62).exp() * 0.45 * p.taiko_depth;
                let rim = self.svf1.filter([n, n], 1250.0, 1.8, 2)[0]
                    * (-t / 0.011).exp()
                    * (0.45 + 0.55 * p.punch);
                ((boom * 1.15 + sub + rim) * 1.1).tanh() * 0.95
            }
            Piece::TaikoHigh => {
                // Tight, barking Shime-Daiko (Naruto battle drive!).
                let hz = (188.0 + 130.0 * (-t / 0.014).exp()) * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.67) / RATE).fract();
                let skin = ((TAU * self.phase).sin() + 0.42 * (TAU * self.phase2).sin())
                    * (-t / 0.15).exp();
                let bachi = self.svf1.filter([n, n], 2600.0, 1.8, 2)[0] * (-t / 0.007).exp() * 0.62;
                ((skin + bachi) * 1.25).tanh() * 0.82
            }
            Piece::Hyoshigi => {
                // Crisp Japanese kabuki wooden clacks (marks Naruto threshold snaps!).
                let hz = 1620.0 * tone_mul;
                self.phase = (self.phase + hz / RATE).fract();
                self.phase2 = (self.phase2 + (hz * 1.37) / RATE).fract();
                let clack = ((TAU * self.phase).sin() + 0.72 * (TAU * self.phase2).sin())
                    * (-t / 0.045).exp();
                let snap = self.svf1.filter([n, n], 3600.0, 2.4, 2)[0] * (-t / 0.005).exp() * 0.55;
                (clack * 0.7 + snap) * 0.78
            }
        };

        let out = sig * self.velocity;
        [out * (1.0 - self.pan.max(0.0)), out * (1.0 + self.pan.min(0.0))]
    }
}

/// Compact stereo early-reflection room for realistic acoustic glue.
struct KitRoom {
    l_buf: Vec<f32>,
    r_buf: Vec<f32>,
    l_head: usize,
    r_head: usize,
    lp: [f32; 2],
}

impl KitRoom {
    fn new() -> Self {
        Self {
            l_buf: vec![0.0; 1307],
            r_buf: vec![0.0; 1789],
            l_head: 0,
            r_head: 0,
            lp: [0.0; 2],
        }
    }

    #[inline]
    fn process(&mut self, input: Frame, amount: f32) -> Frame {
        if amount <= 0.001 {
            return input;
        }
        let dl = self.l_buf[self.l_head];
        let dr = self.r_buf[self.r_head];
        self.lp[0] = zap(self.lp[0] + 0.28 * (dr - self.lp[0]));
        self.lp[1] = zap(self.lp[1] + 0.28 * (dl - self.lp[1]));
        let fb = 0.26 + 0.34 * amount;
        self.l_buf[self.l_head] = zap(input[0] * 0.5 + self.lp[0] * fb);
        self.r_buf[self.r_head] = zap(input[1] * 0.5 + self.lp[1] * fb);
        self.l_head = (self.l_head + 1) % self.l_buf.len();
        self.r_head = (self.r_head + 1) % self.r_buf.len();
        let wet = amount * 0.36;
        [input[0] + dl * wet, input[1] + dr * wet]
    }
}

pub struct KitEngine {
    voices: Vec<HitVoice>,
    room: KitRoom,
    last_style: KitStyle,
}

impl KitEngine {
    pub fn new() -> Self {
        Self {
            voices: (0..VOICES)
                .map(|i| HitVoice::new(0xD201_5511_u32.wrapping_add(i as u32 * 4099)))
                .collect(),
            room: KitRoom::new(),
            last_style: KitStyle::MidwestEmo,
        }
    }

    pub fn note_on_with_style(&mut self, pitch: u8, velocity: f32, style: KitStyle) {
        self.last_style = style;
        let piece = map_piece(pitch);
        // Closed hi-hat chokes any ringing open hi-hat cleanly!
        if piece == Piece::ClosedHat {
            for v in &mut self.voices {
                if v.active && v.piece == Piece::OpenHat {
                    v.duration_s = (v.age_s + 0.015).min(v.duration_s);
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
        self.voices[idx].trigger(piece, velocity, style);
    }

    pub fn note_on(&mut self, pitch: u8, _cents: f32, velocity: f32) {
        self.note_on_with_style(pitch, velocity, self.last_style);
    }

    pub fn note_off(&mut self, _pitch: u8) {
        // Percussion rings out naturally.
    }

    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }

    pub fn render_frame(&mut self, params: &KitParams) -> Frame {
        self.last_style = params.style;
        let mut sum = [0.0f32; 2];
        for v in &mut self.voices {
            let s = v.render(params);
            sum[0] += s[0];
            sum[1] += s[1];
        }
        let wet = self.room.process(sum, params.room);
        let gain = 10.0_f32.powf(params.gain_db / 20.0);
        [wet[0] * gain, wet[1] * gain]
    }
}

impl Default for KitEngine {
    fn default() -> Self {
        Self::new()
    }
}
