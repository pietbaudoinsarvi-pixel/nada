//! Physical-modeled plucked string instrument for Midwest Emo clean electric guitar,
//! Japanese Shamisen (bachi snap + sawari buzz), and warm indie bass.
//!
//! Zero heap allocation on the audio thread: all 12 string delay lines are pre-allocated
//! on the control thread. Pairs naturally with `neural_amp` (`boutique_tube` + `open_1x12`).

use super::Svf;
use crate::Frame;
use crate::dsp::zap;
use std::f32::consts::TAU;

const RATE: f32 = crate::SAMPLE_RATE as f32;
const VOICES: usize = 12;
/// Longest delay line supports notes down to ~27 Hz (A0) at 48 kHz.
const MAX_DELAY: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuitarStyle {
    MidwestEmo,
    Shamisen,
    WarmBass,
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
}

struct StringVoice {
    active: bool,
    held: bool,
    age: u64,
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

    fn trigger(&mut self, pitch: u8, cents: f32, velocity: f32, params: &GuitarParams) {
        let semi = (f32::from(pitch) - 69.0) + cents * 0.01;
        let freq = (440.0 * 2.0_f32.powf(semi / 12.0)).clamp(28.0, 4200.0);
        self.active = true;
        self.held = true;
        self.age = 0;
        self.pitch = pitch;
        self.freq_hz = freq;
        self.velocity = velocity.clamp(0.02, 1.0);
        // Spread chords gently across stereo image by pitch register.
        self.pan = ((f32::from(pitch) - 60.0) / 28.0).clamp(-0.75, 0.75);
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

        // Populate initial waveguide excitation with pick-position comb filtering.
        let period = (self.delay_len.round() as usize).clamp(12, MAX_DELAY - 2);
        let pick_offset = ((period as f32 * params.pick_pos.clamp(0.06, 0.48)).round() as usize)
            .clamp(2, period - 2);
        let mut raw = [0.0f32; MAX_DELAY];
        let mut lp = 0.0f32;
        let bright = match params.style {
            GuitarStyle::MidwestEmo => 0.38 + 0.45 * params.twang,
            GuitarStyle::Shamisen => 0.58 + 0.35 * params.twang,
            GuitarStyle::WarmBass => 0.14 + 0.22 * params.twang,
        };
        for item in raw.iter_mut().take(period) {
            let n = self.noise();
            lp += bright * (n - lp);
            *item = lp;
        }
        // Apply pick-position comb (subtracts reflected wave at pick point) + fundamental warmth.
        let gain = (0.55 + 0.55 * self.velocity)
            * match params.style {
                GuitarStyle::MidwestEmo => 0.95,
                GuitarStyle::Shamisen => 0.95,
                GuitarStyle::WarmBass => 1.15,
            };
        for i in 0..period {
            let comb = raw[i] - 0.72 * raw[(i + period - pick_offset) % period];
            let fund = (TAU * i as f32 / period as f32).sin();
            let fund_mix = match params.style {
                GuitarStyle::MidwestEmo => 0.22,
                GuitarStyle::Shamisen => 0.12,
                GuitarStyle::WarmBass => 0.58,
            };
            self.delay[i] = (comb * (1.0 - fund_mix) + fund * fund_mix) * gain;
        }
        // Position write head right after the initial excitation so read_delay(period) starts at 0.
        self.head = period % MAX_DELAY;
        // Short plectrum / bachi attack burst.
        self.burst_len = match params.style {
            GuitarStyle::MidwestEmo => (0.008 * RATE) as usize,
            GuitarStyle::Shamisen => (0.014 * RATE) as usize,
            GuitarStyle::WarmBass => (0.010 * RATE) as usize,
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

        // Compensate fractional delay for loop filter phase (~0.5 sample).
        let read_len = (self.delay_len - 0.5).max(8.0);
        let delayed = self.read_delay(read_len);

        // One-pole string damping low-pass inside the feedback loop.
        let damp_coeff = match params.style {
            GuitarStyle::MidwestEmo => (0.28 + 0.52 * (1.0 - params.damping)).clamp(0.12, 0.88),
            GuitarStyle::Shamisen => (0.34 + 0.48 * (1.0 - params.damping)).clamp(0.15, 0.88),
            GuitarStyle::WarmBass => (0.14 + 0.36 * (1.0 - params.damping)).clamp(0.08, 0.62),
        };
        self.lp_state = zap(self.lp_state + damp_coeff * (delayed - self.lp_state));

        // Subtle string stiffness allpass for glassy open-tuning chime.
        let stiff = match params.style {
            GuitarStyle::MidwestEmo => 0.08 + 0.14 * params.twang,
            GuitarStyle::Shamisen => 0.18 + 0.16 * params.twang,
            GuitarStyle::WarmBass => 0.03,
        };
        let ap = zap(stiff * (self.lp_state - self.allpass_y) + self.allpass_x);
        self.allpass_x = self.lp_state;
        self.allpass_y = ap;

        // Decay factor calibrated to decay_ms (per round-trip period).
        let base_decay_s = (params.decay_ms * 0.001).clamp(0.12, 10.0)
            * match params.style {
                GuitarStyle::MidwestEmo => 1.0,
                GuitarStyle::Shamisen => 0.48,
                GuitarStyle::WarmBass => 1.15,
            };
        let target_s = if self.held {
            base_decay_s
        } else {
            (base_decay_s * 0.28).min(0.45)
        };
        let cycles = (target_s * self.freq_hz).max(4.0);
        let mut feedback = 0.001_f32.powf(1.0 / cycles).clamp(0.92, 0.9994);
        if !self.held {
            self.release_env *= 0.99935;
            feedback *= 0.996;
        }

        // Characteristic Japanese shamisen "sawari" buzz on sustained lower energy.
        let mut loop_sig = ap * feedback;
        if params.style == GuitarStyle::Shamisen {
            let buzz = (loop_sig * (1.6 + 2.4 * params.twang)).tanh() * 0.18 * params.twang;
            loop_sig = (loop_sig + buzz).clamp(-1.4, 1.4);
        }

        // Write back into waveguide ring buffer.
        self.delay[self.head] = zap(loop_sig);
        self.head = (self.head + 1) % MAX_DELAY;

        // DC blocker.
        let dc_out = loop_sig - self.dc_x + 0.996 * self.dc_y;
        self.dc_x = loop_sig;
        self.dc_y = zap(dc_out);

        // Pick / bachi click transient.
        let mut click = 0.0f32;
        if self.burst_left > 0 {
            let env = self.burst_left as f32 / self.burst_len as f32;
            let n = self.noise();
            click = match params.style {
                GuitarStyle::MidwestEmo => n * env * env * 0.14 * (0.4 + params.twang) * self.velocity,
                GuitarStyle::Shamisen => n * env * env * 0.36 * (0.5 + params.twang) * self.velocity,
                GuitarStyle::WarmBass => n * env * env * 0.08 * self.velocity,
            };
            self.burst_left -= 1;
        }

        let raw = dc_out + click;
        // Body & pickup voicing (Telecaster neck/bridge chime vs Shamisen wooden skin vs P-Bass).
        let (body_hz, body_q, chime_hz) = match params.style {
            GuitarStyle::MidwestEmo => (260.0, 1.5, 2900.0),
            GuitarStyle::Shamisen => (540.0, 2.2, 3600.0),
            GuitarStyle::WarmBass => (115.0, 1.3, 900.0),
        };
        let body = self.body_svf.filter([raw, raw], body_hz, body_q, 2)[0] * (0.55 * params.body_res);
        let chime = self.chime_svf.filter([raw, raw], chime_hz, 1.3, 2)[0]
            * match params.style {
                GuitarStyle::MidwestEmo => 0.42 * params.twang,
                GuitarStyle::Shamisen => 0.55 * params.twang,
                GuitarStyle::WarmBass => 0.12 * params.twang,
            };
        let voiced = raw + body + chime;

        let cut = f64::from(params.cutoff_hz.clamp(180.0, 18000.0));
        let filtered = self.tone_svf.filter([voiced, voiced], cut, 0.72, 0)[0];
        let out = filtered * self.release_env * 0.62;

        // Deactivate once silent.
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
        // FACGCE open Midwest Emo tuning harmonics: F3 (174.61), C4 (261.63), G4 (392.00), E5 (659.25)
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
    sympathetic: SympatheticBank,
    last_params: GuitarParams,
    serial: u32,
}

impl GuitarEngine {
    pub fn new() -> Self {
        Self {
            voices: (0..VOICES)
                .map(|i| StringVoice::new(0x51A7_1001_u32.wrapping_add(i as u32 * 7919)))
                .collect(),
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
            },
            serial: 0,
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
        // Reuse same pitch first (natural re-pluck on same string), else free voice, else oldest.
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
        self.voices[idx].trigger(pitch, cents, velocity, params);
    }

    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        let p = self.last_params;
        self.note_on_with_params(pitch, cents, velocity, &p);
    }

    pub fn note_off(&mut self, pitch: u8) {
        for v in &mut self.voices {
            if v.active && v.pitch == pitch {
                v.held = false;
            }
        }
    }

    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }

    pub fn render_frame(&mut self, params: &GuitarParams) -> Frame {
        self.last_params = *params;
        let mut sum = [0.0f32; 2];
        for v in &mut self.voices {
            let s = v.render(params);
            sum[0] += s[0];
            sum[1] += s[1];
        }
        let halo = self.sympathetic.process(sum, params.ring);
        [sum[0] + halo[0], sum[1] + halo[1]]
    }
}

impl Default for GuitarEngine {
    fn default() -> Self {
        Self::new()
    }
}
