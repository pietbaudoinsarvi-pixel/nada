use super::{RATE, amp, drums, lowpass, pad, sampler, synth, texture};
use std::f64::consts::TAU;
type Frame = [f32; 2];

#[derive(Clone, Default)]
struct Voice {
    active: bool,
    age: u64,
    gate: u64,
    velocity: f64,
    ratio: f64,
    sound: usize,
    pitch: u8,
    cursor: f64,
    phase2: f64,
    last_level: f64,
    release_level: f64,
    filter: Frame,
    filter2: Frame,
}
#[derive(Clone, Copy, Default)]
struct Grain {
    phase: f64,
    phase_step: f64,
    cursor: f64,
    balance: f32,
    active: bool,
}
#[derive(Clone)]
struct Cloud {
    grains: [Grain; 24],
    timer: f64,
    rng: u32,
}
impl Default for Cloud {
    fn default() -> Self {
        Self {
            grains: [Grain::default(); 24],
            timer: 0.,
            rng: 1,
        }
    }
}
impl Cloud {
    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        2. * (self.rng as f64 / u32::MAX as f64) - 1.
    }
}
enum Kind {
    Sampler,
    Drums,
    Texture(Vec<Cloud>),
    Synth,
}
pub(crate) struct Instrument {
    kind: Kind,
    sound: Option<usize>,
    pads: Vec<Option<(usize, [f64; 3])>>,
    voices: Vec<Voice>,
    serial: u32,
}
impl Instrument {
    /// Allocate voices and grain slots on the control thread.
    pub(crate) fn new(
        kind: &str,
        sound: Option<usize>,
        pads: Vec<Option<(usize, [f64; 3])>>,
    ) -> Self {
        let count = match kind {
            "texture" => 8,
            "synth" => 16,
            _ => 32,
        };
        let kind = match kind {
            "sampler" => Kind::Sampler,
            "synth" => Kind::Synth,
            "drums" => Kind::Drums,
            "texture" => Kind::Texture(vec![Cloud::default(); count]),
            _ => unreachable!("validated instrument {kind}"),
        };
        Self {
            kind,
            sound,
            pads,
            voices: vec![Voice::default(); count],
            serial: 0,
        }
    }
    pub(crate) fn set_pad(&mut self, pitch: u8, index: usize, value: f64) {
        if let Some(Some((_, p))) = self.pads.get_mut(pitch as usize) {
            p[index] = value;
        }
    }
    pub(crate) fn note_on(
        &mut self,
        pitch: u8,
        velocity: f64,
        duration: u64,
        p: &[f64],
        roots: &[u8],
    ) {
        let sound = match self.kind {
            Kind::Drums => self
                .pads
                .get(pitch as usize)
                .and_then(|slot| slot.map(|(sound, _)| sound)),
            Kind::Synth => None,
            _ => self.sound,
        };
        if sound.is_none() && !matches!(self.kind, Kind::Synth) {
            return;
        }
        let count = match self.kind {
            Kind::Sampler => p[sampler::Slot::voices as usize] as usize,
            _ => self.voices.len(),
        };
        let voices = &self.voices[..count];
        let index = voices.iter().position(|v| !v.active).unwrap_or_else(|| {
            voices
                .iter()
                .enumerate()
                .max_by_key(|(_, v)| v.age)
                .unwrap()
                .0
        });
        let root = sound.and_then(|s| roots.get(s)).copied().unwrap_or(60);
        let ratio = 2f64.powf((pitch as f64 - f64::from(root)) / 12.);
        self.voices[index] = Voice {
            active: true,
            pitch,
            velocity,
            ratio,
            gate: duration,
            sound: sound.unwrap_or(0),
            ..Default::default()
        };
        if let Kind::Texture(clouds) = &mut self.kind {
            self.serial = self.serial.wrapping_add(0x9e3779b9);
            clouds[index] = Cloud {
                rng: self.serial.max(1),
                ..Default::default()
            };
        }
    }
    pub(crate) fn process(&mut self, p: &[f64], sounds: &[Vec<Frame>]) -> Frame {
        let mut output = [0.; 2];
        for (i, v) in self.voices.iter_mut().enumerate() {
            if !v.active {
                continue;
            }
            let frame = match &mut self.kind {
                Kind::Sampler => {
                    if i >= p[sampler::Slot::voices as usize] as usize {
                        v.active = false;
                        continue;
                    }
                    sampler_frame(v, p, &sounds[v.sound])
                }
                Kind::Drums => {
                    let (_, knobs) = self.pads[v.pitch as usize].unwrap();
                    drum_frame(v, p, &sounds[v.sound], knobs)
                }
                Kind::Texture(clouds) => texture_frame(v, p, &sounds[v.sound], &mut clouds[i]),
                Kind::Synth => synth_frame(v, p),
            };
            v.age += 1;
            for c in 0..2 {
                output[c] += frame[c] * v.velocity as f32;
            }
        }
        output
    }
}

fn envelope(v: &mut Voice, attack_ms: f64, decay_ms: f64, sustain: f64, release_ms: f64) -> f32 {
    let age = v.age as f64;
    let level = if v.age < v.gate {
        let attack = attack_ms * (RATE / 1000.);
        let decay = decay_ms * (RATE / 1000.);
        if age < attack {
            age / attack
        } else if age < attack + decay {
            sustain + (1. - sustain) * (1. - (age - attack) / decay)
        } else {
            sustain
        }
    } else {
        if v.age == v.gate {
            v.release_level = v.last_level;
        }
        let elapsed = (v.age - v.gate) as f64;
        let length = release_ms * (RATE / 1000.);
        if elapsed >= length {
            v.active = false;
            return 0.;
        }
        v.release_level * (1. - elapsed / length)
    };
    v.last_level = level;
    level as f32
}

fn interp(sound: &[Frame], position: f64, next: usize) -> Frame {
    let i = position as usize;
    let fraction = (position - i as f64) as f32;
    std::array::from_fn(|c| sound[i][c] + (sound[next][c] - sound[i][c]) * fraction)
}
fn sampler_frame(v: &mut Voice, p: &[f64], sample: &[Frame]) -> Frame {
    use sampler::Slot::*;
    let n = sample.len() as f64;
    if v.age == 0 {
        v.cursor = p[start as usize] * n;
    }
    let finish = p[end as usize] * n;
    let loop_a = (p[loop_start as usize] * n).max(p[start as usize] * n);
    let loop_b = (p[loop_end as usize] * n).min(finish);
    let looping = p[loop_on as usize] >= 0.5 && loop_b - loop_a >= 1.;
    if looping && v.cursor >= loop_b {
        v.cursor = loop_a + (v.cursor - loop_a) % (loop_b - loop_a);
    }
    if v.cursor >= finish || v.cursor >= n {
        v.active = false;
        return [0.; 2];
    }
    let mut next = (v.cursor as usize + 1).min(sample.len() - 1);
    if looping && next as f64 >= loop_b {
        next = loop_a as usize;
    }
    let x = interp(sample, v.cursor, next);
    v.cursor += v.ratio;
    let env = envelope(
        v,
        p[attack_ms as usize],
        p[decay_ms as usize],
        p[sustain as usize],
        p[release_ms as usize],
    );
    let a = lowpass(p[cutoff_hz as usize]) as f32;
    std::array::from_fn(|c| {
        v.filter[c] += a * (x[c] - v.filter[c]);
        v.filter[c] * env
    })
}
fn balance(x: Frame, pan: f64) -> Frame {
    [
        x[0] * (1. - pan.max(0.) as f32),
        x[1] * (1. + pan.min(0.) as f32),
    ]
}
fn drum_frame(v: &mut Voice, p: &[f64], sample: &[Frame], pad: [f64; 3]) -> Frame {
    use pad::Slot::*;
    if v.cursor >= sample.len() as f64 {
        v.active = false;
        return [0.; 2];
    }
    let x = interp(
        sample,
        v.cursor,
        (v.cursor as usize + 1).min(sample.len() - 1),
    );
    v.cursor += 2f64.powf(pad[pitch_semitones as usize] / 12.);
    let gain = amp(p[drums::Slot::gain_db as usize] + pad[gain_db as usize]) as f32;
    balance(x.map(|s| s * gain), pad[pan as usize])
}
fn texture_frame(v: &mut Voice, p: &[f64], sample: &[Frame], cloud: &mut Cloud) -> Frame {
    use texture::Slot::*;
    if sample.is_empty() {
        v.active = false;
        return [0.; 2];
    }
    let env = envelope(v, p[attack_ms as usize], 0., 1., p[release_ms as usize]);
    let duration = p[grain_ms as usize] * (RATE / 1000.);
    let density = p[density_hz as usize];
    if cloud.timer <= 0. {
        let offset = 0.5 * cloud.noise() * p[randomness as usize];
        let pan = cloud.noise() * p[spread as usize];
        if let Some(g) = cloud.grains.iter_mut().find(|g| !g.active) {
            *g = Grain {
                active: true,
                phase: 0.,
                phase_step: 1. / duration,
                cursor: ((p[position as usize] + offset).clamp(0., 1.)) * (sample.len() - 1) as f64,
                balance: pan as f32,
            };
        }
        cloud.timer += RATE / density;
    }
    cloud.timer -= 1.;
    let rate = v.ratio * 2f64.powf(p[pitch_semitones as usize] / 12.);
    let mut x = [0.; 2];
    for g in cloud.grains.iter_mut().filter(|g| g.active) {
        let window = (0.5 - 0.5 * (TAU * g.phase).cos()) as f32;
        let next = (g.cursor as usize + 1) % sample.len();
        let y = balance(interp(sample, g.cursor, next), g.balance as f64);
        for c in 0..2 {
            x[c] += y[c] * window;
        }
        g.cursor += rate;
        if g.cursor >= sample.len() as f64 {
            g.cursor %= sample.len() as f64;
        }
        g.phase += g.phase_step;
        g.active = g.phase < 1.;
    }
    let overlap = (duration * density / (2. * RATE)).max(1.) as f32;
    x.map(|s| s * env / overlap)
}

// Polynomial band-limited steps suppress aliases at oscillator discontinuities.
fn blep(phase: f64, step: f64) -> f64 {
    if phase < step {
        let t = phase / step;
        t + t - t * t - 1.
    } else if phase > 1. - step {
        let t = (phase - 1.) / step;
        t * t + t + t + 1.
    } else {
        0.
    }
}
fn synth_frame(v: &mut Voice, p: &[f64]) -> Frame {
    use synth::Slot::*;
    // ratio is measured from C4 (the default root for a sample-free instrument).
    let step = 261.6255653 * v.ratio / RATE;
    let step2 = step * 2f64.powf(p[detune_cents as usize] / 1200.);
    let saw = 2. * v.cursor - 1. - blep(v.cursor, step);
    let pulse = if v.phase2 < 0.5 { 1. } else { -1. };
    let pulse = pulse + blep(v.phase2, step2) - blep((v.phase2 + 0.5).fract(), step2);
    v.cursor = (v.cursor + step).fract();
    v.phase2 = (v.phase2 + step2).fract();
    let env = envelope(v, p[attack_ms as usize], 0., 1., p[release_ms as usize]);
    let a = lowpass(p[cutoff_hz as usize]) as f32;
    let raw = (saw + (pulse - saw) * p[osc_mix as usize]) as f32;
    v.filter[0] += a * (raw - v.filter[0]);
    v.filter2[0] += a * (v.filter[0] - v.filter2[0]);
    [0.38 * v.filter2[0] * env; 2]
}
