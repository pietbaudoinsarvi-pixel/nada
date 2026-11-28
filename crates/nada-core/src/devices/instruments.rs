use super::{RATE, SamplerWave, Sinc, Svf, amp, drums, pad, sampler, synth, texture};
use crate::dsp::{EDGE, Ramp, TRANSITION, Update, fade, mix};
use std::f64::consts::TAU;
use std::sync::Arc;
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
    phases: [[f64; 2]; 8],
    sub_phase: f64,
    rng: u32,
    initial_ratio: f64,
    event: Option<(usize, u64)>,
    wrapped: bool,
    last: Frame,
    cut: Frame,
    cut_left: u64,
    last_level: f64,
    release_level: f64,
    filter: Svf,
}
impl Voice {
    fn cut(&mut self) {
        if self.active {
            self.active = false;
            self.cut = self.last;
            self.cut_left = TRANSITION;
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Grain {
    phase: f64,
    phase_step: f64,
    speed: f64,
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
    Sampler(Arc<SamplerWave>, &'static Sinc),
    Drums,
    Texture(Vec<Cloud>),
    Synth,
}
pub(crate) type Pad = Option<(usize, [Ramp; 5])>;

pub(crate) struct Instrument {
    kind: Kind,
    sound: Option<usize>,
    pads: Vec<Pad>,
    voices: Vec<Voice>,
    serial: u32,
    previous_ratio: Option<f64>,
}
impl Instrument {
    /// Allocate voices and grain slots on the control thread.
    pub(crate) fn new(
        kind: &str,
        sound: Option<usize>,
        pads: Vec<Pad>,
        sample: Option<(Arc<SamplerWave>, &'static Sinc)>,
    ) -> Self {
        let count = match kind {
            "texture" => 8,
            "synth" => 16,
            _ => 32,
        };
        let kind = match kind {
            "sampler" => {
                let (wave, sinc) = sample.expect("prepared sampler");
                Kind::Sampler(wave, sinc)
            }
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
            previous_ratio: None,
        }
    }
    pub(crate) fn pad_value(&self, pitch: u8, index: usize) -> f64 {
        self.pads[pitch as usize].unwrap().1[index].target()
    }
    pub(crate) fn set_pad(&mut self, pitch: u8, index: usize, value: f64, how: Update) {
        if let Some(Some((_, p))) = self.pads.get_mut(pitch as usize) {
            how.apply(&mut p[index], value);
        }
    }
    pub(crate) fn note_on(
        &mut self,
        pitch: u8,
        velocity: f64,
        duration: u64,
        p: &[f64],
        roots: &[u8],
        event: Option<(usize, u64)>,
    ) {
        if event.is_some() && self.voices.iter().any(|v| v.active && v.event == event) {
            return;
        }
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
            Kind::Sampler(..) => p[sampler::Slot::voices as usize] as usize,
            _ => self.voices.len(),
        };
        if matches!(self.kind, Kind::Drums) {
            let group =
                self.pads[pitch as usize].unwrap().1[pad::Slot::choke_group as usize].target();
            if group != 0. {
                for v in self.voices.iter_mut().filter(|v| v.active) {
                    if self.pads[v.pitch as usize].unwrap().1[pad::Slot::choke_group as usize]
                        .target()
                        == group
                    {
                        v.cut();
                    }
                }
            }
        }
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
        self.serial = self.serial.wrapping_add(0x9e3779b9);
        self.voices[index].cut();
        let Voice { cut, cut_left, .. } = self.voices[index];
        self.voices[index] = Voice {
            cut,
            cut_left,
            active: true,
            pitch,
            velocity,
            ratio,
            gate: if matches!(self.kind, Kind::Sampler(..))
                && p[sampler::Slot::one_shot as usize] != 0.
            {
                u64::MAX
            } else {
                duration
            },
            initial_ratio: self.previous_ratio.unwrap_or(ratio),
            event,
            rng: self.serial.max(1),
            phases: std::array::from_fn(|i| {
                [(i as f64 * 0.371).fract(), (i as f64 * 0.627).fract()]
            }),
            sound: sound.unwrap_or(0),
            ..Default::default()
        };
        self.previous_ratio = Some(ratio);
        if let Kind::Texture(clouds) = &mut self.kind {
            clouds[index] = Cloud {
                rng: self.serial.max(1),
                ..Default::default()
            };
        }
    }
    pub(crate) fn held_keys(&self) -> impl Iterator<Item = (u8, f64)> + '_ {
        self.voices
            .iter()
            .filter(|v| {
                v.event.is_none() && v.active && v.age < v.gate && !matches!(self.kind, Kind::Drums)
            })
            .map(|v| (v.pitch, v.velocity))
    }

    pub(crate) fn release(&mut self, pitch: u8, p: &[f64]) {
        if matches!(self.kind, Kind::Drums)
            || matches!(self.kind, Kind::Sampler(..)) && p[sampler::Slot::one_shot as usize] != 0.
        {
            return;
        }
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.event.is_none() && v.pitch == pitch && v.active)
        {
            v.gate = v.gate.min(v.age);
        }
    }
    pub(crate) fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active || v.cut_left != 0)
    }

    pub(crate) fn end_sequence(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.event.is_some()) {
            v.cut();
        }
    }

    pub(crate) fn inherit(&mut self, old: &mut Self) {
        // The prepared instrument owns the new sample indices and pad targets.
        if let (Kind::Texture(a), Kind::Texture(b)) = (&mut self.kind, &mut old.kind) {
            std::mem::swap(a, b);
        }
        std::mem::swap(&mut self.voices, &mut old.voices);
        self.serial = old.serial;
        self.previous_ratio = old.previous_ratio;
        for (next, before) in self.pads.iter_mut().zip(&old.pads) {
            if let (Some((_, next)), Some((_, before))) = (next, before) {
                for (next, before) in next.iter_mut().zip(before) {
                    next.inherit(*before);
                }
            }
        }
        for v in &mut self.voices {
            v.sound = self
                .sound
                .or_else(|| self.pads[v.pitch as usize].map(|p| p.0))
                .unwrap_or(0);
        }
    }

    pub(crate) fn map_sequence(
        &mut self,
        notes: &[Option<usize>],
        mut remaining: impl FnMut(usize, u64) -> Option<u64>,
    ) {
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let Some((old, lap)) = v.event else { continue };
            let Some((index, new_remaining)) =
                notes[old].and_then(|index| remaining(index, lap).map(|left| (index, left)))
            else {
                v.cut();
                continue;
            };
            v.event = Some((index, lap));
            if v.age < v.gate && v.gate != u64::MAX {
                v.gate = v.age + new_remaining;
            }
        }
    }

    pub(crate) fn process(&mut self, p: &[f64], sounds: &[impl AsRef<[Frame]>]) -> Frame {
        let mut output = [0.; 2];
        // Use a single pad control value per frame, even for overlapping hits.
        let mut ticked = 0u128;
        for (i, slot) in self.voices.iter_mut().enumerate() {
            if !slot.active && slot.cut_left == 0 {
                continue;
            }
            if matches!(&self.kind, Kind::Sampler(..))
                && i >= p[sampler::Slot::voices as usize] as usize
            {
                slot.cut();
            }
            let mut frame = [0.; 2];
            if slot.active {
                let signal = match &mut self.kind {
                    Kind::Sampler(wave, sinc) => {
                        sampler_frame(slot, p, sounds[slot.sound].as_ref().len(), wave, sinc)
                    }
                    Kind::Drums => {
                        let pad = &mut self.pads[slot.pitch as usize].as_mut().unwrap().1;
                        let bit = 1u128 << slot.pitch;
                        let knobs = if ticked & bit == 0 {
                            ticked |= bit;
                            pad.each_mut().map(Ramp::next)
                        } else {
                            pad.each_ref().map(Ramp::value)
                        };
                        drum_frame(slot, p, sounds[slot.sound].as_ref(), knobs)
                    }
                    Kind::Texture(clouds) => {
                        texture_frame(slot, p, sounds[slot.sound].as_ref(), &mut clouds[i])
                    }
                    Kind::Synth => synth_frame(slot, p),
                };
                if slot.active {
                    let velocity = if matches!(self.kind, Kind::Sampler(..)) {
                        1. - (1. - slot.velocity) * p[sampler::Slot::velocity_level as usize]
                    } else {
                        slot.velocity
                    };
                    let gain = fade(slot.age as f64, EDGE as f64) * velocity as f32;
                    frame = signal.map(|x| x * gain);
                    slot.age += 1;
                }
            }
            if slot.cut_left > 0 {
                let gain = fade(slot.cut_left as f64, TRANSITION as f64);
                for (sample, previous) in frame.iter_mut().zip(slot.cut) {
                    *sample += previous * gain;
                }
                slot.cut_left -= 1;
            }
            slot.last = frame;
            for c in 0..2 {
                output[c] += frame[c];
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
        let length = (release_ms * (RATE / 1000.)).max(EDGE as f64);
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
fn sampler_frame(
    v: &mut Voice,
    p: &[f64],
    length: usize,
    wave: &SamplerWave,
    sinc: &Sinc,
) -> Frame {
    use sampler::Slot::*;
    let n = length as f64;
    let begin = p[start as usize] * n;
    let finish = p[end as usize] * n;
    let backwards = p[reverse as usize] != 0.;
    if v.age == 0 {
        v.cursor = if backwards {
            (finish - 1.).max(begin)
        } else {
            begin
        };
    }
    let loop_a = (p[loop_start as usize] * n).max(begin);
    let loop_b = (p[loop_end as usize] * n).min(finish);
    let span = loop_b - loop_a;
    let looping = p[loop_on as usize] != 0. && p[one_shot as usize] == 0. && span >= 1.;
    if looping && ((!backwards && v.cursor >= loop_b) || (backwards && v.cursor < loop_a)) {
        v.cursor = loop_a + (v.cursor - loop_a).rem_euclid(span);
        v.wrapped = true;
    }
    if v.cursor < begin || v.cursor >= finish || v.cursor >= n {
        v.cut();
        return [0.; 2];
    }
    let speed = gliding(v, p[glide_ms as usize])
        * 2f64.powf((p[tune_semitones as usize] + 0.01 * p[fine_cents as usize]) / 12.);
    let seam = (EDGE as f64 * speed).min(span * 0.25);
    let mut x = wave.read(sinc, v.cursor, speed);
    if looping {
        let to_end = loop_b - v.cursor;
        let from_start = v.cursor - loop_a;
        if to_end < seam && to_end >= 0. && (!backwards || v.wrapped) {
            let head = wave.read(sinc, v.cursor - span, speed);
            x = mix(x, head, fade(seam - to_end, 2. * seam));
        } else if from_start < seam && from_start >= 0. && (backwards || v.wrapped) {
            let tail = wave.read(sinc, v.cursor + span, speed);
            x = mix(tail, x, fade(seam + from_start, 2. * seam));
        }
    }
    let to_edge = if backwards {
        v.cursor - begin
    } else {
        finish - v.cursor
    };
    let edge_gain = if looping {
        1.
    } else {
        fade(to_edge / speed, EDGE as f64)
    };
    v.cursor += if backwards { -speed } else { speed };
    let env = envelope(
        v,
        p[attack_ms as usize],
        p[decay_ms as usize],
        p[sustain as usize],
        p[release_ms as usize],
    );
    let sweep = contour(
        v.age,
        p[filter_attack_ms as usize],
        p[filter_decay_ms as usize],
        0.,
    );
    let hz = p[cutoff_hz as usize]
        * 2f64.powf(
            sweep * p[filter_env_octaves as usize]
                - (1. - v.velocity) * p[velocity_filter as usize],
        );
    v.filter
        .filter(x, hz, p[resonance as usize], p[filter_mode as usize] as u8)
        .map(|y| y * env * edge_gain)
}
fn gliding(v: &Voice, ms: f64) -> f64 {
    if ms == 0. {
        return v.ratio;
    }
    let t = (v.age as f64 / (ms * 48.)).min(1.);
    v.initial_ratio * (v.ratio / v.initial_ratio).powf(t)
}
fn contour(age: u64, attack: f64, decay: f64, sustain: f64) -> f64 {
    let ms = age as f64 / 48.;
    if ms < attack {
        ms / attack
    } else if ms < attack + decay {
        1. + (sustain - 1.) * (ms - attack) / decay
    } else {
        sustain
    }
}
fn balance(x: Frame, pan: f64) -> Frame {
    [
        x[0] * (1. - pan.max(0.) as f32),
        x[1] * (1. + pan.min(0.) as f32),
    ]
}
fn drum_frame(v: &mut Voice, p: &[f64], sample: &[Frame], pad: [f64; 5]) -> Frame {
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
    let speed = 2f64.powf(pad[pitch_semitones as usize] / 12.);
    let edge = fade((sample.len() as f64 - v.cursor) / speed, EDGE as f64);
    v.cursor += speed;
    let gain = amp(p[drums::Slot::gain_db as usize] + pad[gain_db as usize]) as f32;
    let decay = pad[decay_ms as usize];
    let envelope = if decay > 0. {
        0.001f64.powf(v.age as f64 / (48. * decay)) as f32
    } else {
        1.
    };
    balance(x.map(|s| s * gain * envelope * edge), pad[pan as usize])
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
        let drift_value = (TAU * 0.11 * v.age as f64 / RATE).sin() * 0.5 * p[drift as usize];
        let scatter = 2f64.powf(cloud.noise() * p[scatter_semitones as usize] / 12.);
        let backwards = (cloud.noise() + 1.) * 0.5 < p[reverse_probability as usize];
        if let Some(g) = cloud.grains.iter_mut().find(|g| !g.active) {
            *g = Grain {
                active: true,
                phase: 0.,
                phase_step: 1. / duration,
                cursor: ((p[position as usize] + offset + drift_value).clamp(0., 1.))
                    * (sample.len() - 1) as f64,
                balance: pan as f32,
                speed: if backwards { -scatter } else { scatter },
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
        g.cursor = (g.cursor + rate * g.speed).rem_euclid(sample.len() as f64);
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
fn oscillator(wave: u8, phase: f64, step: f64) -> f64 {
    match wave {
        1 => {
            (if phase < 0.5 { 1. } else { -1. }) + blep(phase, step)
                - blep((phase + 0.5).fract(), step)
        }
        2 => 1. - 4. * (phase - 0.5).abs(),
        3 => (TAU * phase).sin(),
        _ => 2. * phase - 1. - blep(phase, step),
    }
}
fn synth_frame(v: &mut Voice, p: &[f64]) -> Frame {
    use synth::Slot::*;
    let lfo = (TAU * v.age as f64 / RATE * p[lfo_rate_hz as usize]).sin() * p[lfo_depth as usize];
    let target = p[lfo_target as usize] as u8;
    let mut base = 261.6255653 * gliding(v, p[glide_ms as usize]) / RATE;
    if target == 0 {
        base *= 2f64.powf(lfo / 12.);
    }
    let detune = 2f64.powf(p[detune_cents as usize] / 1200.);
    let count = p[unison as usize] as usize;
    let mut raw = [0.; 2];
    for (i, phases) in v.phases[..count].iter_mut().enumerate() {
        let pan = if count == 1 {
            0.
        } else {
            2. * i as f64 / (count - 1) as f64 - 1.
        };
        let step = (base * 2f64.powf(pan * p[spread_cents as usize] / 1200.)).min(0.49);
        let step_b = (step * detune).min(0.49);
        let a = oscillator(p[wave_a as usize] as u8, phases[0], step);
        let b = oscillator(p[wave_b as usize] as u8, phases[1], step_b);
        phases[0] = (phases[0] + step).fract();
        phases[1] = (phases[1] + step_b).fract();
        let y = (a + (b - a) * p[osc_mix as usize]) / count as f64;
        raw[0] += y * (1. - pan * 0.55);
        raw[1] += y * (1. + pan * 0.55);
    }
    v.rng ^= v.rng << 13;
    v.rng ^= v.rng >> 17;
    v.rng ^= v.rng << 5;
    let extra = p[sub as usize] * (TAU * v.sub_phase).sin()
        + p[noise as usize] * (2. * v.rng as f64 / u32::MAX as f64 - 1.);
    v.sub_phase = (v.sub_phase + base * 0.5).fract();
    let mut sweep = contour(
        v.age.min(v.gate),
        p[filter_attack_ms as usize],
        p[filter_decay_ms as usize],
        p[filter_sustain as usize],
    );
    if v.age >= v.gate {
        let release = p[filter_release_ms as usize] * 48.;
        sweep *= if release > 0. {
            (1. - (v.age - v.gate) as f64 / release).max(0.)
        } else {
            0.
        };
    }
    let hz = p[cutoff_hz as usize]
        * 2f64
            .powf(sweep * p[filter_env_octaves as usize] + if target == 1 { 2. * lfo } else { 0. });
    let env = envelope(
        v,
        p[attack_ms as usize],
        p[decay_ms as usize],
        p[sustain as usize],
        p[release_ms as usize],
    );
    let tremolo = if target == 2 {
        1. - 0.5 * (p[lfo_depth as usize] - lfo)
    } else {
        1.
    };
    v.filter
        .filter(
            raw.map(|y| (y + extra) as f32),
            hz,
            p[resonance as usize],
            0,
        )
        .map(|y| y * env * 0.38 * tremolo as f32)
}
