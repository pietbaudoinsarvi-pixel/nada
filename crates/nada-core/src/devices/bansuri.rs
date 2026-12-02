//! Indian Bamboo Bansuri & Japanese Shakuhachi expressive wind instrument.
//!
//! Features true logarithmic *meend* (continuous semitone pitch-glide between overlapping notes),
//! decoupled embouchure attack scoop, breath-jet FM turbulence, register- and velocity-dependent
//! Nyquist-guarded bamboo harmonics, woody bore formants, delayed natural breath vibrato,
//! pitch-bend (*gamak* / *andolan*) support, and phase-clean stereo air reflections.
//! Zero heap allocation on the audio thread.

use crate::Frame;
use crate::dsp::{AdAaTanh, SvfMono, zap};
use crate::samaveda::{OrnamentGate, PitchOrnament};
use std::f32::consts::TAU;

const RATE: f32 = crate::SAMPLE_RATE as f32;
const AIR_DELAY_LEN: usize = 640;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BansuriStyle {
    Bansuri,
    Shakuhachi,
}

#[derive(Clone, Copy, Debug)]
pub struct BansuriParams {
    pub style: BansuriStyle,
    pub breath: f32,
    pub chiff: f32,
    pub meend_ms: f32,
    pub vibrato_rate_hz: f32,
    pub vibrato_depth: f32,
    pub vibrato_delay_ms: f32,
    pub overblow: f32,
    pub warmth: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
}

pub struct BansuriEngine {
    active: bool,
    held_stack: [u8; 16],
    held_cents: [f32; 16],
    held_contours: [(OrnamentGate, u64); 16],
    contour: OrnamentGate,
    onset: u64,
    clock: u64,
    released_at: Option<u64>,
    held_len: usize,
    /// Current & target pitch in MIDI semitones (for true logarithmic *meend*!).
    current_semi: f32,
    target_semi: f32,
    glide_from: f32,
    glide_phase: f32,
    /// Independent fast embouchure attack scoop (in semitones) so staccato notes stay in tune!
    scoop_semi: f32,
    pitch_bend_semi: f32,
    pitch_bend_smooth: f32,
    velocity: f32,
    env: f32,
    note_age_s: f32,
    chiff_env: f32,
    phase: f32,
    vib_phase: f32,
    drift_phase: f32,
    rng: u32,
    /// Mono SVFs (half the CPU of stereo SVF!)
    jet_fm_bp: SvfMono,
    breath_bp: SvfMono,
    chiff_bp: SvfMono,
    body_lp: SvfMono,
    bore_wood_bp: SvfMono,
    bore_air_bp: SvfMono,
    tube_adaa: AdAaTanh,
    /// Phase-clean stereo air delay (applied ONLY to breath/chiff & soft diffused room tail!)
    air_delay: Vec<f32>,
    air_head: usize,
    room_lp: f32,
    tail_energy: f32,
}

impl BansuriEngine {
    pub fn new() -> Self {
        Self::with_air_delay(vec![0.0; AIR_DELAY_LEN])
    }

    pub(crate) fn clear(&mut self) {
        let mut air_delay = std::mem::take(&mut self.air_delay);
        air_delay.fill(0.0);
        *self = Self::with_air_delay(air_delay);
    }

    fn with_air_delay(air_delay: Vec<f32>) -> Self {
        Self {
            active: false,
            held_stack: [0; 16],
            held_cents: [0.0; 16],
            held_contours: Default::default(),
            contour: Default::default(),
            onset: 0,
            clock: 0,
            released_at: None,
            held_len: 0,
            current_semi: 69.0,
            target_semi: 69.0,
            glide_from: 69.0,
            glide_phase: 1.0,
            scoop_semi: 0.0,
            pitch_bend_semi: 0.0,
            pitch_bend_smooth: 0.0,
            velocity: 0.7,
            env: 0.0,
            note_age_s: 0.0,
            chiff_env: 0.0,
            phase: 0.0,
            vib_phase: 0.0,
            drift_phase: 0.0,
            rng: 0xBA45_0211,
            jet_fm_bp: SvfMono::default(),
            breath_bp: SvfMono::default(),
            chiff_bp: SvfMono::default(),
            body_lp: SvfMono::default(),
            bore_wood_bp: SvfMono::default(),
            bore_air_bp: SvfMono::default(),
            tube_adaa: AdAaTanh::default(),
            air_delay,
            air_head: 0,
            room_lp: 0.0,
            tail_energy: 0.0,
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        2.0 * (self.rng as f32 / u32::MAX as f32) - 1.0
    }

    #[inline]
    fn pitch_to_semi(pitch: u8, cents: f32) -> f32 {
        f32::from(pitch) + cents * 0.01
    }

    pub fn set_pitch_bend(&mut self, semitones: f64) {
        self.pitch_bend_semi = (semitones as f32).clamp(-12.0, 12.0);
    }

    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        self.note_on_ornament(pitch, cents, velocity, Default::default());
    }

    pub(crate) fn note_on_ornament(
        &mut self,
        pitch: u8,
        cents: f32,
        velocity: f32,
        contour: OrnamentGate,
    ) {
        let descending = matches!(self.contour.ornament, PitchOrnament::Karsana { .. })
            || matches!(contour.ornament, PitchOrnament::Karsana { .. });
        let continuation = descending && self.released_at.is_some_and(|at| self.clock - at <= 1);
        let legato = (self.held_len > 0 || continuation) && self.env > 0.04;
        self.change_contour(contour, self.clock, legato);
        self.released_at = None;
        let semi = Self::pitch_to_semi(pitch, cents);
        // Push onto mono priority stack (deduplicating same pitch).
        if let Some(pos) = self.held_stack[..self.held_len]
            .iter()
            .position(|&p| p == pitch)
        {
            for i in pos..self.held_len - 1 {
                self.held_stack[i] = self.held_stack[i + 1];
                self.held_cents[i] = self.held_cents[i + 1];
                self.held_contours[i] = self.held_contours[i + 1];
            }
            self.held_len -= 1;
        }
        if self.held_len < self.held_stack.len() {
            self.held_stack[self.held_len] = pitch;
            self.held_cents[self.held_len] = cents;
            self.held_contours[self.held_len] = (contour, self.clock);
            self.held_len += 1;
        } else {
            self.held_stack[self.held_len - 1] = pitch;
            self.held_cents[self.held_len - 1] = cents;
            self.held_contours[self.held_len - 1] = (contour, self.clock);
        }

        self.glide_to(semi);
        self.velocity = velocity.clamp(0.05, 1.0);
        self.active = true;
        if !legato {
            // Fresh breath: snap target semi & apply a fast, graceful 45 ms embouchure scoop (-24c)
            // completely decoupled from long legato meend_ms so staccato notes stay cleanly in tune!
            self.current_semi = semi;
            self.glide_phase = 1.0;
            self.scoop_semi = -0.24;
            self.note_age_s = 0.0;
            self.chiff_env = 1.0;
        } else {
            // Legato meend glide: keep breath continuous, tiny grace accent, let vibrato settle cleanly
            if !descending {
                self.chiff_env = (self.chiff_env + 0.16).min(0.42);
            }
            self.note_age_s *= 0.45;
        }
    }

    pub fn note_off(&mut self, pitch: u8) {
        if let Some(pos) = self.held_stack[..self.held_len]
            .iter()
            .position(|&p| p == pitch)
        {
            for i in pos..self.held_len - 1 {
                self.held_stack[i] = self.held_stack[i + 1];
                self.held_cents[i] = self.held_cents[i + 1];
                self.held_contours[i] = self.held_contours[i + 1];
            }
            self.held_len -= 1;
            if self.held_len > 0 {
                let top = self.held_len - 1;
                let (contour, onset) = self.held_contours[top];
                self.change_contour(contour, onset, true);
                self.glide_to(Self::pitch_to_semi(
                    self.held_stack[top],
                    self.held_cents[top],
                ));
            } else {
                self.released_at = Some(self.clock);
            }
        }
    }

    /// On a legato hand-off, keep the instantaneous pitch continuous even
    /// when the next held contour resumes halfway through a different step.
    fn change_contour(&mut self, contour: OrnamentGate, onset: u64, legato: bool) {
        if legato {
            let previous = self.contour.eval(self.clock - self.onset).0;
            let next = contour.eval(self.clock - onset).0;
            if previous != next {
                self.current_semi += 0.01 * (previous - next);
                self.glide_from = self.current_semi;
                self.glide_phase = 0.;
            }
        }
        self.contour = contour;
        self.onset = onset;
    }

    fn glide_to(&mut self, target: f32) {
        if target != self.target_semi {
            self.glide_from = self.current_semi;
            self.glide_phase = 0.0;
            self.target_semi = target;
        }
    }

    pub fn sounding(&self) -> bool {
        self.active && (self.held_len > 0 || self.env > 1e-4 || self.tail_energy > 1e-5)
    }

    pub fn render_frame(&mut self, params: &BansuriParams) -> Frame {
        self.render_with_glide(params, true)
    }

    pub(crate) fn render_with_glide(&mut self, params: &BansuriParams, expressive: bool) -> Frame {
        if !self.active {
            return [0.0; 2];
        }

        let (bend, amplitude, bow) = self.contour.eval(self.clock - self.onset);
        self.clock += 1;
        let held = self.held_len > 0;
        let atk_s = (params.attack_ms * 0.001).clamp(0.004, 1.0);
        let rel_s = (params.release_ms * 0.001).clamp(0.015, 4.0);
        let target_env = if held { self.velocity } else { 0.0 };
        let coeff = if target_env > self.env {
            1.0 - (-1.0 / (atk_s * RATE)).exp()
        } else {
            1.0 - (-1.0 / (rel_s * RATE)).exp()
        };
        self.env = zap(self.env + coeff * (target_env - self.env));

        // True logarithmic *meend* pitch glide (in semitones!) + fast 45 ms decoupled embouchure scoop
        let meend_s = (params.meend_ms * 0.001).clamp(0.004, 1.6);
        let glide_err = self.target_semi - self.current_semi;
        if expressive {
            if self.glide_phase < 1.0 {
                self.glide_phase = (self.glide_phase + 1.0 / (meend_s * RATE)).min(1.0);
                let u = self.glide_phase;
                let weight = u * u * u * (10.0 + u * (-15.0 + 6.0 * u));
                self.current_semi = self.glide_from + weight * (self.target_semi - self.glide_from);
            }
        } else {
            // Preserve the sound of existing projects when pure tuning is off.
            let glide = 1.0 - (-3.5 / (meend_s * RATE)).exp();
            self.current_semi += glide * glide_err;
            self.glide_from = self.current_semi;
            self.glide_phase = 0.0;
        }
        self.scoop_semi = zap(self.scoop_semi * 0.99954); // ~45 ms settle
        self.pitch_bend_smooth += 0.004 * (self.pitch_bend_semi - self.pitch_bend_smooth);

        // Delayed organic breath vibrato (dips gracefully during active meend glides, blooms on swara)
        self.note_age_s += 1.0 / RATE;
        let delay_s = (params.vibrato_delay_ms * 0.001).max(0.01);
        let vib_ramp = ((self.note_age_s - delay_s) / 0.35).clamp(0.0, 1.0);
        let glide_suppress = 1.0 / (1.0 + 4.0 * glide_err.abs());
        let vib_env = vib_ramp * vib_ramp * (3.0 - 2.0 * vib_ramp) * glide_suppress;
        self.vib_phase = (self.vib_phase + params.vibrato_rate_hz / RATE).fract();
        self.drift_phase = (self.drift_phase + 0.37 / RATE).fract();
        let slow_drift_semi = (TAU * self.drift_phase).sin() * 0.035;
        let sine = (TAU * self.vib_phase).sin();
        let vib_lfo = if expressive && params.vibrato_rate_hz <= 2.2 {
            // The squared excursion spends more of each cycle near its low turning point.
            let excursion = 0.5 + 0.5 * sine;
            2.0 * excursion * excursion - 1.0
        } else {
            sine
        };
        let vib_semi = vib_lfo * vib_env * params.vibrato_depth * 0.24;

        // Breath-jet turbulence FM (±2.5..6 cents alive embouchure flutter)
        let white = self.noise();
        let (_, jet_fm, _) = self.jet_fm_bp.process(white, 340.0, 0.8);
        let fm_semi = jet_fm * (0.025 + 0.045 * (params.breath + self.chiff_env));

        let eff_semi = self.current_semi
            + self.scoop_semi
            + self.pitch_bend_smooth
            + vib_semi
            + slow_drift_semi
            + fm_semi
            + bend * 0.01;
        let inst_hz = (440.0 * 2.0_f32.powf((eff_semi - 69.0) / 12.0)).clamp(70.0, 6000.0);

        self.phase = (self.phase + inst_hz / RATE).fract();
        let w = TAU * self.phase;

        // Register- & velocity-dependent Nyquist-guarded bamboo harmonics:
        // Low octave is warm/woody with stronger h2/h3; high octave is luminous & pure.
        let blow = (params.overblow * (0.35 + 0.65 * self.env)).clamp(0.0, 1.0);
        let reg_factor = ((1200.0 - inst_hz) / 900.0).clamp(0.18, 1.0);
        let nyq_guard = |k: f32| -> f32 {
            let f = k * inst_hz;
            if f > 0.43 * RATE {
                0.0
            } else if f > 0.34 * RATE {
                (0.43 * RATE - f) / (0.09 * RATE)
            } else {
                1.0
            }
        };
        let (h2, h3, h4, h5) = match params.style {
            BansuriStyle::Bansuri => (
                (0.20 + 0.28 * blow) * (0.65 + 0.35 * reg_factor) * nyq_guard(2.0),
                (0.07 + 0.14 * blow) * reg_factor * nyq_guard(3.0),
                (0.025 + 0.055 * blow) * reg_factor * nyq_guard(4.0),
                0.015 * blow * reg_factor * nyq_guard(5.0),
            ),
            BansuriStyle::Shakuhachi => (
                (0.18 + 0.22 * blow) * (0.65 + 0.35 * reg_factor) * nyq_guard(2.0),
                (0.14 + 0.24 * blow) * (0.7 + 0.3 * reg_factor) * nyq_guard(3.0),
                (0.035 + 0.075 * blow) * reg_factor * nyq_guard(4.0),
                0.030 * blow * reg_factor * nyq_guard(5.0),
            ),
        };
        let core = w.sin()
            + h2 * (2.0 * w).sin()
            + h3 * (3.0 * w).sin()
            + h4 * (4.0 * w).sin()
            + h5 * (5.0 * w).sin();
        // Anti-aliased ADAA warm bamboo saturation (zero aliasing in high register!)
        let tube = self.tube_adaa.process(core * (0.72 + 0.42 * blow));

        // Pitch-tracking breath noise + decaying embouchure chiff burst (~55 ms)
        let breath_hz = (inst_hz * 2.75).clamp(720.0, 5200.0);
        let breath_scale = match params.style {
            BansuriStyle::Bansuri => 0.24 * params.breath,
            BansuriStyle::Shakuhachi => 0.42 * params.breath,
        };
        let (_, air_bp, _) = self.breath_bp.process(white, breath_hz, 1.85);
        let air = air_bp * (breath_scale + 0.09 * bow);

        self.chiff_env = zap(self.chiff_env * 0.9990);
        let chiff_hz = (inst_hz * 3.8).clamp(1400.0, 6200.0);
        let (_, chiff_bp, _) = self.chiff_bp.process(white, chiff_hz, 2.3);
        let chiff_sig = chiff_bp
            * self.chiff_env
            * params.chiff
            * match params.style {
                BansuriStyle::Bansuri => 0.34,
                BansuriStyle::Shakuhachi => 0.56,
            };

        let amp_vib =
            (1.0 + 0.065 * vib_lfo * vib_env * params.vibrato_depth + 0.03 * jet_fm) * amplitude;
        let tonal_in = tube * 0.74 * self.env * amp_vib;
        let air_in = (air + chiff_sig) * self.env * amp_vib;

        // Warm bamboo lowpass + dual fixed bamboo-bore resonances (520 Hz wood chest + 1550 Hz bore)
        let lp_hz =
            (2400.0 + (1.0 - params.warmth) * 6500.0 + blow * 3500.0).clamp(1200.0, 14500.0);
        let (tonal_lp, _, _) = self
            .body_lp
            .process(tonal_in, lp_hz * (1. - 0.38 * bow), 0.72);
        let (_, wood_chest, _) = self.bore_wood_bp.process(tonal_lp, 520.0, 1.35);
        let (_, bore_air, _) = self.bore_air_bp.process(tonal_lp + air_in, 1550.0, 1.6);
        let tonal_mono = (tonal_lp + wood_chest * (0.24 * params.warmth) + bore_air * 0.12) * 0.68;

        // Phase-clean stereo: keep tonal fundamental dead-center & phase-pure (NO 75 Hz comb!),
        // apply micro-stereo reflection ONLY to breath/chiff air + soft LPF room reflection tail!
        let room_send = air_in * 0.58 + tonal_mono * 0.14;
        self.room_lp = zap(self.room_lp + 0.24 * (room_send - self.room_lp));
        let delayed_air = self.air_delay[self.air_head];
        self.air_delay[self.air_head] = zap(self.room_lp);
        self.air_head = (self.air_head + 1) % AIR_DELAY_LEN;

        let spread = 0.26 * (0.35 + 0.65 * params.warmth);
        let out_l = tonal_mono + air_in * 0.45 + delayed_air * spread;
        let out_r = tonal_mono + air_in * 0.45 - delayed_air * spread * 0.88;

        self.tail_energy = zap(self.tail_energy * 0.996 + delayed_air.abs() * 0.004);
        if !held && self.env < 1e-4 && self.tail_energy < 1e-5 {
            self.active = false;
            self.env = 0.0;
            return [0.0; 2];
        }
        [out_l, out_r]
    }
}

impl Default for BansuriEngine {
    fn default() -> Self {
        Self::new()
    }
}
