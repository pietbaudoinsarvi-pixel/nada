//! Physical-modeled plucked string & Midwest Emo chord engine for clean FACGCE electric guitar,
//! aggressive biting Midwest Emo / post-hardcore open-tuning chord structures (`emo_drive`),
//! Japanese Shamisen (bachi snap + sawari buzz), and warm indie bass.
//!
//! Zero heap allocation on the audio thread: all 24 string delay lines and 32 pending strum slots
//! are pre-allocated on the control thread. Pairs naturally with `neural_amp` (`tweed_grit`,
//! `high_gain_wavenet`, `boutique_tube` + `open_1x12` or `vintage_4x12`).

use super::Svf;
use crate::Frame;
use crate::dsp::zap;
use std::f32::consts::TAU;

const RATE: f32 = crate::SAMPLE_RATE as f32;
const VOICES: usize = 24;
const PENDING_CAP: usize = 32;
/// Longest delay line supports notes down to ~27 Hz (A0) at 48 kHz.
const MAX_DELAY: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuitarStyle {
    MidwestEmo,
    Shamisen,
    WarmBass,
    EmoDrive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuitarVoicing {
    /// Single plucked string (classic lead / arpeggio).
    Single,
    /// Sparkling FACGCE Midwest Emo maj9 voicing (`1 - 5 - maj7 - 9 - 10`).
    FacgceMaj9,
    /// Open DAEAC#E wide ringing add9 voicing (`1 - 5 - 8 - 9 - 10`).
    DaeacAdd9,
    /// Yearning math-rock / Midwest Emo minor-11 voicing (`1 - 5 - b7 - 9 - 11`).
    EmoM11,
    /// Aggressive biting maj7/octave minor-2nd rub (`1 - 5 - maj7 - 8 - 12`) that snarls in Neural Amp.
    ClusterBite,
    /// Dense sub + upper-overtone Midwest Emo wall (`-8 - 1 - 5 - maj7 - 9 - 12`).
    OvertoneWall,
}

impl GuitarVoicing {
    /// Chord intervals in semitones relative to played note, with string weights & organic micro-detune.
    fn intervals(self) -> &'static [(i8, f32, f32)] {
        // (semitone_offset, velocity_weight, micro_detune_cents)
        match self {
            Self::Single => &[(0, 1.0, 0.0)],
            Self::FacgceMaj9 => &[
                (0, 0.96, -2.0),
                (7, 0.86, 1.5),
                (11, 0.84, -1.5),
                (14, 0.80, 3.0),
                (16, 0.74, -2.5),
            ],
            Self::DaeacAdd9 => &[
                (0, 0.96, -2.0),
                (7, 0.88, 1.8),
                (12, 0.82, -1.2),
                (14, 0.82, 3.2),
                (16, 0.74, -2.0),
            ],
            Self::EmoM11 => &[
                (0, 0.96, -2.0),
                (7, 0.86, 1.5),
                (10, 0.84, -1.8),
                (14, 0.80, 2.8),
                (17, 0.74, -2.2),
            ],
            Self::ClusterBite => &[
                (0, 1.0, -2.5),
                (7, 0.90, 2.0),
                (11, 0.88, -3.5),
                (12, 0.88, 3.5),
                (19, 0.72, -1.5),
            ],
            Self::OvertoneWall => &[
                (-12, 0.78, -3.0),
                (0, 1.0, -1.5),
                (7, 0.90, 2.2),
                (11, 0.84, -2.5),
                (14, 0.78, 3.5),
                (19, 0.68, -2.0),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GuitarParams {
    pub style: GuitarStyle,
    pub pick_pos: f32,
    pub twang: f32,
    pub ring: f32,
    pub damping: f32,
    pub body_res: f32,
    pub decay_ms: f32,
    pub cutoff_hz: f32,
    pub stereo_width: f32,
    pub voicing: GuitarVoicing,
    pub strum_ms: f32,
    pub grit: f32,
}

#[derive(Clone, Copy, Default)]
struct PendingPluck {
    active: bool,
    countdown: u32,
    root_pitch: u8,
    pitch: u8,
    cents: f32,
    velocity: f32,
}

struct StringVoice {
    active: bool,
    held: bool,
    age: u64,
    root_pitch: u8,
    pitch: u8,
    freq_hz: f32,
    velocity: f32,
    pan: f32,
    delay: Vec<f32>,
    head: usize,
    delay_len: f32,
    lp_state: f32,
    dc_x: f32,
    dc_y: f32,
    allpass_y: f32,
    allpass_x: f32,
    burst_left: usize,
    burst_len: usize,
    release_env: f32,
    rng: u32,
    body_svf: Svf,
    tone_svf: Svf,
    chime_svf: Svf,
}

impl StringVoice {
    fn new(seed: u32) -> Self {
        Self {
            active: false,
            held: false,
            age: 0,
            root_pitch: 0,
            pitch: 0,
            freq_hz: 220.0,
            velocity: 0.0,
            pan: 0.0,
            delay: vec![0.0; MAX_DELAY],
            head: 0,
            delay_len: 218.0,
            lp_state: 0.0,
            dc_x: 0.0,
            dc_y: 0.0,
            allpass_y: 0.0,
            allpass_x: 0.0,
            burst_left: 0,
            burst_len: 1,
            release_env: 1.0,
            rng: seed.max(1),
            body_svf: Svf::default(),
            tone_svf: Svf::default(),
            chime_svf: Svf::default(),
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
        root_pitch: u8,
        pitch: u8,
        cents: f32,
        velocity: f32,
        params: &GuitarParams,
    ) {
        let semi = (f32::from(pitch) - 69.0) + cents * 0.01;
        let freq = (440.0 * 2.0_f32.powf(semi / 12.0)).clamp(28.0, 4200.0);
        self.active = true;
        self.held = true;
        self.age = 0;
        self.root_pitch = root_pitch;
        self.pitch = pitch;
        self.freq_hz = freq;
        self.velocity = velocity.clamp(0.02, 1.0);
        self.pan = ((f32::from(pitch) - 60.0) / 26.0).clamp(-0.78, 0.78);
        self.delay_len = (RATE / freq).clamp(11.0, (MAX_DELAY - 4) as f32);
        self.delay.fill(0.0);
        self.head = 0;
        self.lp_state = 0.0;
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        self.allpass_y = 0.0;
        self.allpass_x = 0.0;
        self.release_env = 1.0;
        self.body_svf.reset();
        self.tone_svf.reset();
        self.chime_svf.reset();

        let period = (self.delay_len.round() as usize).clamp(12, MAX_DELAY - 2);
        let pick_offset = ((period as f32 * params.pick_pos.clamp(0.06, 0.48)).round() as usize)
            .clamp(2, period - 2);
        let mut raw = [0.0f32; MAX_DELAY];
        let mut lp = 0.0f32;
        let bright = match params.style {
            GuitarStyle::MidwestEmo => 0.38 + 0.45 * params.twang,
            GuitarStyle::Shamisen => 0.58 + 0.35 * params.twang,
            GuitarStyle::WarmBass => 0.14 + 0.22 * params.twang,
            GuitarStyle::EmoDrive => 0.52 + 0.42 * params.twang,
        };
        for item in raw.iter_mut().take(period) {
            let n = self.noise();
            lp += bright * (n - lp);
            *item = lp;
        }
        let gain = (0.55 + 0.55 * self.velocity)
            * match params.style {
                GuitarStyle::MidwestEmo => 0.95,
                GuitarStyle::Shamisen => 0.95,
                GuitarStyle::WarmBass => 1.15,
                GuitarStyle::EmoDrive => 1.16,
            };
        for i in 0..period {
            let comb = raw[i] - 0.72 * raw[(i + period - pick_offset) % period];
            let ph = TAU * i as f32 / period as f32;
            let fund = ph.sin();
            let overtones = (2.0 * ph).sin() * 0.34 + (3.0 * ph).sin() * 0.20;
            let (fund_mix, harm_mix) = match params.style {
                GuitarStyle::MidwestEmo => (0.22, 0.0),
                GuitarStyle::Shamisen => (0.12, 0.0),
                GuitarStyle::WarmBass => (0.58, 0.0),
                GuitarStyle::EmoDrive => (0.24, 0.22),
            };
            self.delay[i] =
                (comb * (1.0 - fund_mix - harm_mix) + fund * fund_mix + overtones * harm_mix)
                    * gain;
        }
        self.head = period % MAX_DELAY;
        self.burst_len = match params.style {
            GuitarStyle::MidwestEmo => (0.008 * RATE) as usize,
            GuitarStyle::Shamisen => (0.014 * RATE) as usize,
            GuitarStyle::WarmBass => (0.010 * RATE) as usize,
            GuitarStyle::EmoDrive => (0.013 * RATE) as usize,
        };
        self.burst_left = self.burst_len;
    }

    #[inline]
    fn read_delay(&self, delay_samples: f32) -> f32 {
        let len = MAX_DELAY as f32;
        let pos = (self.head as f32 - delay_samples + len) % len;
        let i0 = pos as usize;
        let i1 = (i0 + 1) % MAX_DELAY;
        let frac = pos - i0 as f32;
        self.delay[i0] + (self.delay[i1] - self.delay[i0]) * frac
    }

    #[inline]
    fn render(&mut self, params: &GuitarParams) -> Frame {
        if !self.active {
            return [0.0; 2];
        }
        self.age += 1;

        let read_len = (self.delay_len - 0.5).max(8.0);
        let delayed = self.read_delay(read_len);

        let damp_coeff = match params.style {
            GuitarStyle::MidwestEmo => (0.28 + 0.52 * (1.0 - params.damping)).clamp(0.12, 0.88),
            GuitarStyle::Shamisen => (0.34 + 0.48 * (1.0 - params.damping)).clamp(0.15, 0.88),
            GuitarStyle::WarmBass => (0.14 + 0.36 * (1.0 - params.damping)).clamp(0.08, 0.62),
            GuitarStyle::EmoDrive => (0.34 + 0.54 * (1.0 - params.damping)).clamp(0.14, 0.92),
        };
        self.lp_state = zap(self.lp_state + damp_coeff * (delayed - self.lp_state));

        let stiff = match params.style {
            GuitarStyle::MidwestEmo => 0.08 + 0.14 * params.twang,
            GuitarStyle::Shamisen => 0.18 + 0.16 * params.twang,
            GuitarStyle::WarmBass => 0.03,
            GuitarStyle::EmoDrive => 0.14 + 0.18 * params.twang,
        };
        let ap = zap(stiff * (self.lp_state - self.allpass_y) + self.allpass_x);
        self.allpass_x = self.lp_state;
        self.allpass_y = ap;

        let base_decay_s = (params.decay_ms * 0.001).clamp(0.12, 10.0)
            * match params.style {
                GuitarStyle::MidwestEmo => 1.0,
                GuitarStyle::Shamisen => 0.48,
                GuitarStyle::WarmBass => 1.15,
                GuitarStyle::EmoDrive => 0.95,
            };
        let target_s = if self.held {
            base_decay_s
        } else if params.style == GuitarStyle::EmoDrive {
            // Crisp palm-mute choke on staccato emo chord stabs
            (base_decay_s * 0.15).min(0.20)
        } else {
            (base_decay_s * 0.28).min(0.45)
        };
        let cycles = (target_s * self.freq_hz).max(4.0);
        let mut feedback = 0.001_f32.powf(1.0 / cycles).clamp(0.92, 0.9994);
        if !self.held {
            self.release_env *= if params.style == GuitarStyle::EmoDrive {
                0.9984
            } else {
                0.99935
            };
            feedback *= 0.996;
        }

        let mut loop_sig = ap * feedback;
        if params.style == GuitarStyle::Shamisen {
            let buzz = (loop_sig * (1.6 + 2.4 * params.twang)).tanh() * 0.18 * params.twang;
            loop_sig = (loop_sig + buzz).clamp(-1.4, 1.4);
        } else if params.style == GuitarStyle::EmoDrive {
            // Strictly passive harmonic saturation inside the waveguide: |tanh(k*x)/k| <= |x|,
            // so fret bite adds rich overtones without ever pushing feedback gain above unity.
            let k = 1.8 + 1.4 * params.grit;
            let sat = (loop_sig * k).tanh() / k;
            let amt = 0.22 + 0.35 * params.grit;
            loop_sig = loop_sig * (1.0 - amt) + sat * amt;
        }

        self.delay[self.head] = zap(loop_sig);
        self.head = (self.head + 1) % MAX_DELAY;

        let dc_out = loop_sig - self.dc_x + 0.996 * self.dc_y;
        self.dc_x = loop_sig;
        self.dc_y = zap(dc_out);

        let mut click = 0.0f32;
        if self.burst_left > 0 {
            let env = self.burst_left as f32 / self.burst_len as f32;
            let n = self.noise();
            click = match params.style {
                GuitarStyle::MidwestEmo => {
                    n * env * env * 0.14 * (0.4 + params.twang) * self.velocity
                }
                GuitarStyle::Shamisen => {
                    n * env * env * 0.36 * (0.5 + params.twang) * self.velocity
                }
                GuitarStyle::WarmBass => n * env * env * 0.08 * self.velocity,
                GuitarStyle::EmoDrive => {
                    n * env * env * 0.30 * (0.55 + params.twang) * self.velocity
                }
            };
            self.burst_left -= 1;
        }

        let raw = dc_out + click;
        // Telecaster chime vs aggressive biting emo twin-pickup snarl vs Shamisen vs P-Bass
        let (body_hz, body_q, chime_hz) = match params.style {
            GuitarStyle::MidwestEmo => (260.0, 1.5, 2900.0),
            GuitarStyle::Shamisen => (540.0, 2.2, 3600.0),
            GuitarStyle::WarmBass => (115.0, 1.3, 900.0),
            GuitarStyle::EmoDrive => (210.0, 1.4, 2150.0),
        };
        let body = self.body_svf.filter([raw, raw], body_hz, body_q, 2)[0] * (0.55 * params.body_res);
        let chime = self.chime_svf.filter([raw, raw], chime_hz, 1.35, 2)[0]
            * match params.style {
                GuitarStyle::MidwestEmo => 0.42 * params.twang,
                GuitarStyle::Shamisen => 0.55 * params.twang,
                GuitarStyle::WarmBass => 0.12 * params.twang,
                GuitarStyle::EmoDrive => 0.64 * (0.35 + params.twang),
            };
        let voiced = raw + body + chime;

        let cut = f64::from(params.cutoff_hz.clamp(180.0, 18000.0));
        let filtered = self.tone_svf.filter([voiced, voiced], cut, 0.72, 0)[0];
        let out = filtered * self.release_env * 0.62;

        if (self.age > (0.12 * RATE) as u64 && out.abs() < 1e-5 && self.lp_state.abs() < 1e-5)
            || self.release_env < 1e-4
        {
            self.active = false;
        }

        let pan = self.pan * params.stereo_width;
        [out * (1.0 - pan.max(0.0)), out * (1.0 + pan.min(0.0))]
    }
}

/// Sympathetic FACGCE open-string halo bank (4 resonant combs tuned to F3, C4, G4, E5)
/// excited gently by played notes when `ring > 0`.
struct SympatheticBank {
    lines: [Vec<f32>; 4],
    heads: [usize; 4],
    lens: [usize; 4],
    lp: [f32; 4],
}

impl SympatheticBank {
    fn new() -> Self {
        let freqs = [174.614_f32, 261.626, 391.995, 659.255];
        let lens = freqs.map(|f| (RATE / f).round() as usize);
        let lines = lens.map(|l| vec![0.0; l + 2]);
        Self {
            lines,
            heads: [0; 4],
            lens,
            lp: [0.0; 4],
        }
    }

    #[inline]
    fn process(&mut self, input: Frame, amount: f32) -> Frame {
        if amount <= 0.001 {
            return [0.0; 2];
        }
        let mono = 0.5 * (input[0] + input[1]) * 0.025 * amount;
        let mut out = [0.0f32; 2];
        let pans = [-0.55_f32, 0.45, -0.35, 0.65];
        let fb = 0.992 + 0.0055 * amount;
        for (i, &pan) in pans.iter().enumerate() {
            let len = self.lens[i];
            let h = self.heads[i];
            let d = self.lines[i][h];
            self.lp[i] = zap(self.lp[i] + 0.35 * (d - self.lp[i]));
            self.lines[i][h] = zap(mono + self.lp[i] * fb);
            self.heads[i] = (h + 1) % len;
            let s = self.lp[i] * amount * 0.34;
            out[0] += s * (1.0 - pan.max(0.0));
            out[1] += s * (1.0 + pan.min(0.0));
        }
        out
    }
}

pub struct GuitarEngine {
    voices: Vec<StringVoice>,
    pending: [PendingPluck; PENDING_CAP],
    sympathetic: SympatheticBank,
    last_params: GuitarParams,
    serial: u32,
    grit_dc_x: [f32; 2],
    grit_dc_y: [f32; 2],
}

impl GuitarEngine {
    pub fn new() -> Self {
        Self {
            voices: (0..VOICES)
                .map(|i| StringVoice::new(0x51A7_1001_u32.wrapping_add(i as u32 * 7919)))
                .collect(),
            pending: [PendingPluck::default(); PENDING_CAP],
            sympathetic: SympatheticBank::new(),
            last_params: GuitarParams {
                style: GuitarStyle::MidwestEmo,
                pick_pos: 0.22,
                twang: 0.55,
                ring: 0.35,
                damping: 0.32,
                body_res: 0.45,
                decay_ms: 2400.0,
                cutoff_hz: 9500.0,
                stereo_width: 0.42,
                voicing: GuitarVoicing::Single,
                strum_ms: 20.0,
                grit: 0.0,
            },
            serial: 0,
            grit_dc_x: [0.0; 2],
            grit_dc_y: [0.0; 2],
        }
    }

    fn trigger_string(
        &mut self,
        root_pitch: u8,
        pitch: u8,
        cents: f32,
        velocity: f32,
        params: &GuitarParams,
    ) {
        let idx = self
            .voices
            .iter()
            .position(|v| v.active && v.pitch == pitch)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, v)| v.age)
                    .map_or(0, |(i, _)| i)
            });
        self.voices[idx].trigger(root_pitch, pitch, cents, velocity, params);
    }

    fn queue_pluck(
        &mut self,
        countdown: u32,
        root_pitch: u8,
        pitch: u8,
        cents: f32,
        velocity: f32,
    ) {
        if let Some(slot) = self.pending.iter_mut().find(|p| !p.active) {
            *slot = PendingPluck {
                active: true,
                countdown,
                root_pitch,
                pitch,
                cents,
                velocity,
            };
        }
    }

    pub fn note_on_with_params(
        &mut self,
        pitch: u8,
        cents: f32,
        velocity: f32,
        params: &GuitarParams,
    ) {
        self.last_params = *params;
        self.serial = self.serial.wrapping_add(1);
        let intervals = params.voicing.intervals();
        let count = intervals.len();
        if count <= 1 {
            self.trigger_string(pitch, pitch, cents, velocity, params);
            return;
        }
        // Alternate downstroke and upstroke for organic Midwest Emo / post-hardcore strumming.
        let upstroke = self.serial.is_multiple_of(2) && params.strum_ms > 2.0;
        let total_strum_samples = (params.strum_ms.clamp(0.0, 80.0) * 0.001 * RATE).round();
        let step_samples = total_strum_samples / (count - 1) as f32;
        let chord_scale = 1.0 / (count as f32).powf(0.62);
        for (i, &(semi, weight, micro_c)) in intervals.iter().enumerate() {
            let note_i32 = i32::from(pitch) + i32::from(semi);
            if !(24..=108).contains(&note_i32) {
                continue;
            }
            let string_pitch = note_i32 as u8;
            let order = if upstroke { count - 1 - i } else { i };
            let delay = (order as f32 * step_samples).round() as u32;
            let string_vel = (velocity * weight * chord_scale).clamp(0.05, 1.0);
            let string_cents = cents + micro_c;
            if delay == 0 {
                self.trigger_string(pitch, string_pitch, string_cents, string_vel, params);
            } else {
                self.queue_pluck(delay, pitch, string_pitch, string_cents, string_vel);
            }
        }
    }

    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        let p = self.last_params;
        self.note_on_with_params(pitch, cents, velocity, &p);
    }

    pub fn note_off(&mut self, pitch: u8) {
        for v in &mut self.voices {
            if v.active && (v.root_pitch == pitch || v.pitch == pitch) {
                v.held = false;
            }
        }
        for p in &mut self.pending {
            if p.active && p.root_pitch == pitch {
                p.active = false;
            }
        }
    }

    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active) || self.pending.iter().any(|p| p.active)
    }

    pub fn render_frame(&mut self, params: &GuitarParams) -> Frame {
        self.last_params = *params;
        for i in 0..PENDING_CAP {
            if self.pending[i].active {
                if self.pending[i].countdown == 0 {
                    let p = self.pending[i];
                    self.pending[i].active = false;
                    self.trigger_string(p.root_pitch, p.pitch, p.cents, p.velocity, params);
                } else {
                    self.pending[i].countdown -= 1;
                }
            }
        }

        let mut sum = [0.0f32; 2];
        for v in &mut self.voices {
            let s = v.render(params);
            sum[0] += s[0];
            sum[1] += s[1];
        }
        let halo = self.sympathetic.process(sum, params.ring);
        let mut out = [sum[0] + halo[0], sum[1] + halo[1]];

        // Warm asymmetric pre-amp grit: creates rich intermodulation between maj7 / add9 / m11 intervals.
        let grit = params.grit.clamp(0.0, 1.0);
        if grit > 0.001 {
            let drive = 1.0 + grit * 6.5;
            let bias = 0.14 * grit;
            for (ch, sample) in out.iter_mut().enumerate() {
                let x = *sample;
                let driven = (x * drive + bias).tanh() - bias.tanh();
                let dc = driven - self.grit_dc_x[ch] + 0.995 * self.grit_dc_y[ch];
                self.grit_dc_x[ch] = driven;
                self.grit_dc_y[ch] = zap(dc);
                let compensated = dc * (0.72 / (1.0 + grit * 0.45));
                *sample = x * (1.0 - grit) + compensated * grit;
            }
        }
        out
    }
}

impl Default for GuitarEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midwest_emo_voicings_and_cluster_bite_produce_rich_finite_audio() {
        let mut single_eng = GuitarEngine::new();
        let mut cluster_eng = GuitarEngine::new();
        let mut facgce_eng = GuitarEngine::new();

        let single_p = GuitarParams {
            style: GuitarStyle::MidwestEmo,
            pick_pos: 0.22,
            twang: 0.65,
            ring: 0.45,
            damping: 0.28,
            body_res: 0.45,
            decay_ms: 2200.0,
            cutoff_hz: 10500.0,
            stereo_width: 0.55,
            voicing: GuitarVoicing::Single,
            strum_ms: 0.0,
            grit: 0.0,
        };
        let cluster_p = GuitarParams {
            style: GuitarStyle::EmoDrive,
            voicing: GuitarVoicing::ClusterBite,
            strum_ms: 18.0,
            grit: 0.60,
            ..single_p
        };
        let facgce_p = GuitarParams {
            style: GuitarStyle::MidwestEmo,
            voicing: GuitarVoicing::FacgceMaj9,
            strum_ms: 26.0,
            grit: 0.24,
            ..single_p
        };

        single_eng.note_on_with_params(53, 0.0, 0.9, &single_p);
        cluster_eng.note_on_with_params(53, 0.0, 0.9, &cluster_p);
        facgce_eng.note_on_with_params(53, 0.0, 0.9, &facgce_p);

        let measure = |eng: &mut GuitarEngine, p: &GuitarParams| {
            let mut peak = 0.0f32;
            let mut energy = 0.0f64;
            for _ in 0..12_000 {
                let f = eng.render_frame(p);
                assert!(f[0].is_finite() && f[1].is_finite());
                peak = peak.max(f[0].abs()).max(f[1].abs());
                energy += f64::from(f[0]) * f64::from(f[0]) + f64::from(f[1]) * f64::from(f[1]);
            }
            (peak, (energy / 24_000.0).sqrt())
        };

        let (_, single_rms) = measure(&mut single_eng, &single_p);
        let (cluster_peak, cluster_rms) = measure(&mut cluster_eng, &cluster_p);
        let (facgce_peak, facgce_rms) = measure(&mut facgce_eng, &facgce_p);

        assert!(cluster_peak > 0.14 && cluster_peak < 2.5, "peak {cluster_peak}");
        assert!(facgce_peak > 0.10 && facgce_peak < 2.5, "peak {facgce_peak}");
        assert!(
            cluster_rms > single_rms * 1.15,
            "emo cluster wall should carry stronger body than single string: {cluster_rms} vs {single_rms}"
        );
        assert!(facgce_rms > 0.02, "facgce maj9 should sustain richly: {facgce_rms}");

        cluster_eng.note_off(53);
        assert!(cluster_eng.voices.iter().filter(|v| v.active).all(|v| !v.held));
    }
}
