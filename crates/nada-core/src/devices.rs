//! The public parameter registry. A row defines both its TOML name and its DSP slot.
pub mod chimera;
mod effects;
pub mod experimental;
mod instruments;
pub mod neural_amp;
mod sinc;
pub(crate) use effects::Effect;
pub(crate) use instruments::Instrument;
pub(crate) use mixer::Slot as MixerSlot;
pub(crate) use pad::Slot as PadSlot;
pub(crate) use sinc::{SamplerWave, Sinc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Continuous,
    Stepped,
    Switch,
    Choice(&'static [&'static str]),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Linear,
    Logarithmic,
}

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub unit: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub description: &'static str,
    pub control: Control,
    pub scale: Scale,
}
impl Param {
    pub fn is_discrete(&self) -> bool {
        self.control != Control::Continuous
    }
    pub fn accepts(&self, value: f64) -> bool {
        (self.min..=self.max).contains(&value) && (!self.is_discrete() || value.fract() == 0.0)
    }
}

#[derive(Debug)]
pub struct Spec {
    category: Category,
    pub name: &'static str,
    pub params: &'static [Param],
}

#[derive(Debug)]
enum Category {
    Instrument,
    Effect,
    Strip,
}

impl Spec {
    pub fn is_instrument(&self) -> bool {
        matches!(self.category, Category::Instrument)
    }
    pub fn is_effect(&self) -> bool {
        matches!(self.category, Category::Effect)
    }
}

macro_rules! control {
    () => { super::Control::Continuous };
    (integer) => { super::Control::Stepped };
    (switch) => { super::Control::Switch };
    (log) => { super::Control::Continuous };
    ([$($word:literal),+]) => { super::Control::Choice(&[$($word),+]) };
}
macro_rules! scale {
    (log) => {
        super::Scale::Logarithmic
    };
    ($($rest:tt)*) => {
        super::Scale::Linear
    };
}
macro_rules! devices {
    ($( $category:ident $device:ident { $( $knob:ident ($unit:literal, $min:expr, $max:expr, $default:expr, $desc:literal $(, $style:tt)? ) ),* $(,)? } )*) => {
        $(mod $device {
            // Field names are also the indices DSP uses to read the parameter block.
            #[allow(non_camel_case_types, dead_code)]
            pub(crate) enum Slot { $( $knob ),* }
            pub(super) const SPEC: super::Spec = super::Spec {
                category: super::Category::$category, name: stringify!($device), params: &[$(super::Param {
                    name: stringify!($knob), unit:$unit, min:$min, max:$max, default:$default,
                    description:$desc, control:control!($($style)?), scale:scale!($($style)?),
                }),*],
            };
        })*
        static DEVICES: &[Spec] = &[$($device::SPEC),*];
    }
}

devices! {
    Strip mixer {
        gain_db("dB", -96., 24., 0., "Sets the output level after the insert effects."),
        pan("balance", -1., 1., 0., "Moves the stereo balance from left to right."),
        mute("switch", 0., 1., 0., "Silences this channel.", switch),
        solo("switch", 0., 1., 0., "Isolates this channel.", switch),
    }
    Strip pad {
        gain_db("dB", -96., 24., 0., "Sets the level of this drum hit."),
        pitch_semitones("semitones", -36., 36., 0., "Raises or lowers the pitch of this hit."),
        pan("balance", -1., 1., 0., "Places this hit to the left or right."),
        decay_ms("ms", 0., 10000., 0., "Shortens the hit with a falling envelope. Zero plays the whole sample.", log),
        choke_group("group", 0., 16., 0., "Silences earlier hits in the same group. Zero leaves them ringing.", integer),
    }
    Strip send {
        gain_db("dB", -96., 12., 0., "Sets how much of the channel reaches this return."),
    }
    Instrument sampler {
        attack_ms("ms", 0., 5000., 3., "Fades a note in from silence.", log),
        decay_ms("ms", 0., 5000., 120., "Sets the time from the attack peak to the held level.", log),
        sustain("fraction", 0., 1., 1., "Sets the level while the key stays down."),
        release_ms("ms", 0., 10000., 80., "Sets how long a released key fades.", log),
        start("fraction", 0., 1., 0., "Starts playback this far into the sound."),
        end("fraction", 0., 1., 1., "Stops playback at this fraction of the sound."),
        loop_on("switch", 0., 1., 0., "Repeats the selected loop region while the note sounds.", switch),
        loop_start("fraction", 0., 1., 0., "Sets the beginning of the repeating region."),
        loop_end("fraction", 0., 1., 1., "Sets the end of the repeating region."),
        cutoff_hz("Hz", 20., 22000., 20000., "Moves the sampler filter edge up or down.", log),
        voices("voices", 1., 32., 16., "Maximum simultaneous notes; new notes steal the oldest.", integer),
        resonance("Q", 0.5, 12., 0.707, "Brings out the frequencies around the cutoff."),
        filter_env_octaves("octaves", -8., 8., 0., "Sweeps the cutoff up or down with each note."),
        filter_attack_ms("ms", 0., 5000., 0., "Sets how slowly the filter sweep opens.", log),
        filter_decay_ms("ms", 0., 10000., 250., "Sets how quickly the filter sweep settles.", log),
        glide_ms("ms", 0., 2000., 0., "Slides into a note from the previous pitch.", log),
        tune_semitones("semitones", -48., 48., 0., "Transposes the sample across the keyboard."),
        fine_cents("cents", -100., 100., 0., "Fine-tunes the pitch between semitones."),
        filter_mode("mode", 0., 2., 0., "Pass lows, highs or a band around the cutoff.", ["low_pass", "high_pass", "band_pass"]),
        velocity_level("fraction", 0., 1., 1., "Makes soft key strikes quieter."),
        velocity_filter("octaves", 0., 8., 0., "Darkens the filter on softer key strikes."),
        reverse("switch", 0., 1., 0., "Plays the selected sample region backwards.", switch),
        one_shot("switch", 0., 1., 0., "Plays through key release to the end of the sample.", switch),
        loop_xfade_ms("ms", 0., 250., 15., "Crossfade length at loop boundaries.", log),
    }
    Instrument drums {
        gain_db("dB", -96., 24., 0., "Raises or lowers the whole kit; hits play through to their end."),
    }
    Instrument texture {
        position("fraction", 0., 1., 0.5, "Chooses the center of the region that grains come from."),
        grain_ms("ms", 8., 400., 120., "Sets the length of each soft-edged grain.", log),
        density_hz("Hz", 1., 50., 18., "Sets how many new grains start each second.", log),
        spread("fraction", 0., 1., 0.3, "Widens grain placement across the stereo field."),
        pitch_semitones("semitones", -48., 48., 0., "Shifts the pitch of all grains."),
        randomness("fraction", 0., 1., 0.18, "Scatters grains around the chosen sample position."),
        attack_ms("ms", 0., 5000., 80., "Sets how slowly the cloud swells in.", log),
        release_ms("ms", 0., 10000., 500., "Sets how long the cloud fades after key release.", log),
        drift("fraction", 0., 1., 0., "Moves the grain center slowly across the sample."),
        scatter_semitones("semitones", 0., 24., 0., "Varies the pitch of each new grain."),
        reverse_probability("fraction", 0., 1., 0., "Sets the chance that a grain runs backwards."),
        freeze("switch", 0., 1., 0., "Freezes the grain playhead position for infinite evolving clouds.", switch),
    }
    Instrument synth {
        osc_mix("fraction", 0., 1., 0.35, "Blends the first oscillator into the second."),
        detune_cents("cents", -100., 100., 7., "Tunes the second oscillator relative to the first."),
        cutoff_hz("Hz", 20., 22000., 2200., "Darkens or brightens both oscillators.", log),
        attack_ms("ms", 0., 5000., 8., "Sets how quickly the note reaches full level.", log),
        release_ms("ms", 0., 10000., 140., "Sets the fade after the key lifts.", log),
        resonance("Q", 0.5, 12., 0.707, "Brings out the frequencies around the cutoff."),
        filter_env_octaves("octaves", -8., 8., 0., "Sweeps the cutoff up or down with each note."),
        filter_attack_ms("ms", 0., 5000., 0., "Sets how slowly the filter sweep opens.", log),
        filter_decay_ms("ms", 0., 10000., 250., "Sets how quickly the filter sweep settles.", log),
        filter_sustain("fraction", 0., 1., 0., "Holds this fraction of the filter sweep while the key is down."),
        filter_release_ms("ms", 0., 10000., 120., "Sets how slowly the filter settles after release.", log),
        glide_ms("ms", 0., 2000., 0., "Slides into a note from the previous pitch.", log),
        wave_a("wave", 0., 3., 0., "Chooses the first oscillator shape.", ["saw", "pulse", "triangle", "sine"]),
        wave_b("wave", 0., 3., 1., "Chooses the second oscillator shape.", ["saw", "pulse", "triangle", "sine"]),
        sub("fraction", 0., 1., 0., "Adds a sine one octave below the first oscillator."),
        noise("fraction", 0., 1., 0., "Adds unpitched hiss to the oscillators."),
        decay_ms("ms", 0., 5000., 120., "Sets the fall from the attack peak to sustain.", log),
        sustain("fraction", 0., 1., 1., "Sets the level of a held key."),
        lfo_rate_hz("Hz", 0.02, 30., 3., "Sets the speed of the repeating sweep.", log),
        lfo_depth("fraction", 0., 1., 0., "Turns up vibrato, filter movement or tremolo."),
        lfo_target("target", 0., 2., 0., "Chooses what the repeating sweep moves.", ["pitch", "filter", "level"]),
        unison("voices", 1., 8., 1., "Layers slightly different oscillators on each key.", integer),
        spread_cents("cents", 0., 100., 12., "Detunes the unison layers from each other."),
        lfo_wave("wave", 0., 4., 0., "Chooses the repeating sweep shape.", ["sine", "triangle", "saw", "square", "random"]),
        lfo_sync("switch", 0., 1., 0., "Locks the repeating sweep speed to project tempo.", switch),
        lfo_beats("beats", 0.0625, 16., 1., "Sets sweep cycle length in quarter-note beats when synced.", log),
        pulse_width("fraction", 0.05, 0.95, 0.5, "Sets duty cycle of pulse oscillators."),
        filter_mode("mode", 0., 3., 0., "Pass lows (12 or 24 dB/oct), a band or highs around the cutoff.", ["low_pass", "low_pass_24", "band_pass", "high_pass"]),
        velocity_filter("octaves", 0., 4., 0., "Darkens the filter on softer key strikes."),
    }
    Effect eq {
        low_db("dB", -24., 24., 0., "Boosts or cuts the bass below the low shelf frequency."),
        mid_db("dB", -24., 24., 0., "Boosts or cuts the first swept bell."),
        high_db("dB", -24., 24., 0., "Boosts or cuts the treble above the high shelf frequency."),
        low_cut_hz("Hz", 0., 20000., 0., "Removes lows below this frequency. Zero bypasses the cut.", log),
        high_cut_hz("Hz", 20., 22000., 22000., "Removes highs above this frequency. Maximum bypasses the cut.", log),
        low_shelf_hz("Hz", 20., 20000., 240., "Moves the bass shelf up or down.", log),
        high_shelf_hz("Hz", 20., 20000., 3200., "Moves the treble shelf up or down.", log),
        mid_hz("Hz", 20., 22000., 1000., "Centers the first bell on this frequency.", log),
        mid_q("Q", 0.1, 12., 0.707, "Narrows the first bell as the value rises.", log),
        bell2_hz("Hz", 20., 22000., 3200., "Centers the second bell on this frequency.", log),
        bell2_db("dB", -24., 24., 0., "Boosts or cuts the second bell."),
        bell2_q("Q", 0.1, 12., 0.707, "Narrows the second bell as the value rises.", log),
    }
    Effect filter {
        cutoff_hz("Hz", 20., 22000., 3500., "Moves the filter edge up or down.", log),
        resonance("Q", 0.5, 12., 0.707, "Emphasizes frequencies around the edge."),
        mode("mode", 0., 2., 0., "Pass lows, highs or a band around the cutoff.", ["low_pass", "high_pass", "band_pass"]),
    }
    Effect compressor {
        threshold_db("dB", -60., 0., -18., "Sets the level where peaks begin getting softer."),
        ratio("ratio", 1., 20., 4., "Controls how strongly loud passages are reduced."),
        attack_ms("ms", 0.1, 200., 10., "Lets a short attack through before gain reduction.", log),
        release_ms("ms", 5., 3000., 130., "Sets how quickly the level returns after a peak.", log),
        makeup_db("dB", -12., 24., 0., "Changes the level after compression."),
        knee_db("dB", 0., 24., 0., "Softens the transition into gain reduction."),
        mix("fraction", 0., 1., 1., "Blends the compressed signal with the original."),
        sc_hp_hz("Hz", 0., 400., 80., "Sidechain high-pass to stop sub-bass pumping.", log),
    }
    Effect saturation {
        drive_db("dB", 0., 36., 6., "Pushes the signal harder into distortion."),
        mix("fraction", 0., 1., 0.5, "Blends the saturated tone with the original."),
        character("mode", 0., 3., 0., "Chooses how the peaks break up.", ["tape", "tube", "hard_clip", "fold"]),
        tone_hz("Hz", 100., 22000., 22000., "Rolls off brightness after distortion. Maximum leaves it open.", log),
    }
    Effect delay {
        time_ms("ms", 1., 4000., 320., "Sets the echo spacing when sync is off.", log),
        sync("switch", 0., 1., 1., "Locks the echo spacing to the project tempo.", switch),
        time_beats("beats", 0.015625, 2., 0.5, "Sets echo spacing in quarter-note beats when synced."),
        feedback("fraction", 0., 0.96, 0.35, "Feeds echoes back for more repeats."),
        mix("fraction", 0., 1., 0.25, "Blends the echoes with the original."),
        ping_pong("switch", 0., 1., 0., "Sends successive repeats to alternating sides.", switch),
        feedback_cutoff_hz("Hz", 20., 22000., 22000., "Darkens each repeat. Maximum leaves it clear.", log),
        freeze("switch", 0., 1., 0., "Holds the delay buffer in an infinite loop.", switch),
    }
    Effect reverb {
        size("fraction", 0., 1., 0.65, "Changes the room dimensions and spacing of reflections."),
        decay_s("s", 0.15, 14., 2.8, "Sets how long the reverberation takes to fade by about 60 dB.", log),
        damping("fraction", 0., 1., 0.42, "Softens the high end of successive reflections."),
        mix("fraction", 0., 1., 0.24, "Blends the room tail with the original; use 1 on a return."),
        pre_delay_ms("ms", 0., 500., 0., "Leaves space before the first room reflections.", log),
        low_cut_hz("Hz", 0., 5000., 0., "Removes bass from the tail. Zero leaves it full.", log),
        high_cut_hz("Hz", 100., 22000., 22000., "Softens the top of the tail. Maximum leaves it open.", log),
        width("ratio", 0., 2., 1., "Narrows or widens the room around its center."),
        mod_depth("depth", 0., 2., 1., "Modulation depth; 0 for static dry rooms."),
        freeze("switch", 0., 1., 0., "Freezes the reverb tail into an infinite ambient drone.", switch),
        shimmer("fraction", 0., 1., 0., "Blends an octave-up pitch-shifted layer into the feedback tail."),
    }
    Effect modulation {
        mode("mode", 0., 4., 0., "Choose a moving double, comb sweep, phase sweep, ring mod or frequency shift.", ["chorus", "flanger", "phaser", "ring_mod", "freq_shift"]),
        rate_hz("Hz", 0.02, 2000., 0.4, "Sets how quickly the sound sweeps or carrier rate for ring_mod.", log),
        depth("fraction", 0., 1., 0.55, "Widens the pitch movement, filter sweep or modulation depth."),
        mix("fraction", 0., 1., 0.45, "Blends the moving sound with the original."),
        feedback("fraction", -0.95, 0.95, 0.2, "Feeds the moving signal back for a deeper sweep."),
        shift_hz("Hz", -500., 500., 0., "Linear frequency shift in Hz for freq_shift mode."),
    }
    Effect width {
        width("ratio", 0., 2., 1., "Sets stereo spread. Zero centers the entire signal."),
        mono_below_hz("Hz", 0., 2000., 0., "Centers bass below this frequency. Zero preserves stereo bass.", log),
    }
    Effect limiter {
        ceiling_db("dB", -30., 0., -1., "Caps the absolute sample peak on both channels."),
        release_ms("ms", 5., 3000., 90., "Sets how quickly gain recovers after limiting.", log),
    }
}

pub fn specs() -> &'static [Spec] {
    DEVICES
}
pub fn spec(name: &str) -> Option<&'static Spec> {
    DEVICES.iter().find(|s| s.name == name)
}

const RATE: f64 = crate::SAMPLE_RATE as f64;
fn amp(db: f64) -> f64 {
    10.0_f64.powf(db / 20.0)
}
fn lowpass(hz: f64) -> f64 {
    -(-std::f64::consts::TAU * hz / RATE).exp_m1()
}
fn blend(dry: [f32; 2], wet: [f32; 2], mix: f64) -> [f32; 2] {
    crate::dsp::mix(dry, wet, mix as f32)
}

#[cfg(test)]
mod tests;

/// Topology-preserving state-variable filter. Integrators stay continuous under automation.
#[derive(Clone, Copy)]
pub(crate) struct Svf {
    first: [f32; 2],
    second: [f32; 2],
    last_hz: f64,
    last_g: f32,
}
impl Default for Svf {
    fn default() -> Self {
        Self {
            first: [0.; 2],
            second: [0.; 2],
            last_hz: -1.,
            last_g: 0.,
        }
    }
}
impl Svf {
    pub(crate) fn reset(&mut self) {
        self.first = [0.; 2];
        self.second = [0.; 2];
    }
    #[inline]
    fn tan_g(&mut self, hz: f64) -> f32 {
        let clamped = hz.clamp(0., 22000.);
        if clamped != self.last_hz {
            self.last_hz = clamped;
            self.last_g = (std::f64::consts::PI * clamped / RATE).tan() as f32;
        }
        self.last_g
    }
    #[inline]
    fn run(&mut self, x: [f32; 2], g: f32, k: f32, m: [f32; 3]) -> [f32; 2] {
        let a = 1. / (1. + g * (g + k));
        std::array::from_fn(|c| {
            let band = a * (self.first[c] + g * (x[c] - self.second[c]));
            let low = self.second[c] + g * band;
            self.first[c] = crate::dsp::zap(2. * band - self.first[c]);
            self.second[c] = crate::dsp::zap(2. * low - self.second[c]);
            x[c] * m[0] + band * m[1] + low * m[2]
        })
    }
    #[inline]
    pub(crate) fn filter(&mut self, x: [f32; 2], hz: f64, q: f64, mode: u8) -> [f32; 2] {
        let g = self.tan_g(hz);
        let k = (1. / q) as f32;
        let m = match mode {
            1 => [1., -k, -1.],
            2 => [0., 1., 0.],
            _ => [0., 0., 1.],
        };
        self.run(x, g, k, m)
    }
    #[inline]
    pub(crate) fn allpass(&mut self, x: [f32; 2], hz: f64, q: f64) -> [f32; 2] {
        let g = self.tan_g(hz);
        let k = (1. / q) as f32;
        self.run(x, g, k, [1., -2. * k, 0.])
    }
}
