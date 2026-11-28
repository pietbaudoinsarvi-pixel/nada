//! The public parameter registry. A row defines both its TOML name and its DSP slot.
mod effects;
mod instruments;
pub(crate) use effects::Effect;
pub(crate) use instruments::Instrument;
pub(crate) use mixer::Slot as MixerSlot;
pub(crate) use pad::Slot as PadSlot;

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub unit: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub description: &'static str,
    pub discrete: bool,
}
impl Param {
    pub fn is_discrete(&self) -> bool {
        self.discrete
    }
    pub fn accepts(&self, value: f64) -> bool {
        (self.min..=self.max).contains(&value) && (!self.discrete || value.fract() == 0.0)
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

macro_rules! discrete {
    () => {
        false
    };
    (integer) => {
        true
    };
}
macro_rules! devices {
    ($( $category:ident $device:ident { $( $knob:ident ($unit:literal, $min:expr, $max:expr, $default:expr, $desc:literal $(, $integer:ident)? ) ),* $(,)? } )*) => {
        $(mod $device {
            // Field names are also the indices DSP uses to read the parameter block.
            #[allow(non_camel_case_types, dead_code)]
            pub(crate) enum Slot { $( $knob ),* }
            pub(super) const SPEC: super::Spec = super::Spec {
                category: super::Category::$category, name: stringify!($device), params: &[$(super::Param {
                    name: stringify!($knob), unit:$unit, min:$min, max:$max, default:$default,
                    description:$desc, discrete:discrete!($($integer)?),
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
        mute("switch", 0., 1., 0., "Silence this channel when set to 1.", integer),
        solo("switch", 0., 1., 0., "Isolate this channel when set to 1.", integer),
    }
    Strip pad {
        gain_db("dB", -96., 24., 0., "Sets the level of this drum hit."),
        pitch_semitones("semitones", -36., 36., 0., "Raises or lowers the pitch of this hit."),
        pan("balance", -1., 1., 0., "Places this hit to the left or right."),
    }
    Strip send {
        gain_db("dB", -96., 12., 0., "Sets how much of the channel reaches this return."),
    }
    Instrument sampler {
        attack_ms("ms", 0., 5000., 3., "Fades a note in from silence."),
        decay_ms("ms", 0., 5000., 120., "Sets the time from the attack peak to the held level."),
        sustain("fraction", 0., 1., 1., "Sets the level while the key stays down."),
        release_ms("ms", 0., 10000., 80., "Sets how long a released key fades."),
        start("fraction", 0., 1., 0., "Starts playback this far into the sound."),
        end("fraction", 0., 1., 1., "Stops playback at this fraction of the sound."),
        loop_on("switch", 0., 1., 0., "Repeat the loop region while the sound plays when set to 1.", integer),
        loop_start("fraction", 0., 1., 0., "Sets the beginning of the repeating region."),
        loop_end("fraction", 0., 1., 1., "Sets the end of the repeating region."),
        cutoff_hz("Hz", 20., 22000., 20000., "Shaves off high frequencies above this pitch."),
        voices("voices", 1., 32., 16., "Maximum simultaneous notes; new notes steal the oldest.", integer),
    }
    Instrument drums {
        gain_db("dB", -96., 24., 0., "Raises or lowers the whole kit; hits play through to their end."),
    }
    Instrument texture {
        position("fraction", 0., 1., 0.5, "Chooses the center of the region that grains come from."),
        grain_ms("ms", 8., 400., 120., "Sets the length of each soft-edged grain."),
        density_hz("Hz", 1., 50., 18., "Sets how many new grains start each second."),
        spread("fraction", 0., 1., 0.3, "Widens grain placement across the stereo field."),
        pitch_semitones("semitones", -36., 36., 0., "Shifts the pitch of all grains."),
        randomness("fraction", 0., 1., 0.18, "Scatters grains around the chosen sample position."),
        attack_ms("ms", 0., 5000., 80., "Sets how slowly the cloud swells in."),
        release_ms("ms", 0., 10000., 500., "Sets how long the cloud fades after key release."),
    }
    Instrument synth {
        osc_mix("fraction", 0., 1., 0.35, "Blends the first saw oscillator into a second pulse oscillator."),
        detune_cents("cents", -100., 100., 7., "Tunes the second oscillator relative to the first."),
        cutoff_hz("Hz", 20., 22000., 2200., "Darkens or brightens both oscillators."),
        attack_ms("ms", 0., 5000., 8., "Sets how quickly the note reaches full level."),
        release_ms("ms", 0., 10000., 140., "Sets the fade after the key lifts."),
    }
    Effect eq {
        low_db("dB", -24., 24., 0., "Boosts or cuts the bass below 240 Hz."),
        mid_db("dB", -24., 24., 0., "Boosts or cuts the middle between 240 Hz and 3.2 kHz."),
        high_db("dB", -24., 24., 0., "Boosts or cuts the treble above 3.2 kHz."),
    }
    Effect filter {
        cutoff_hz("Hz", 20., 22000., 3500., "Moves the filter edge up or down."),
        resonance("Q", 0.5, 12., 0.707, "Emphasizes frequencies around the edge."),
        mode("mode", 0., 2., 0., "Select 0 low-pass, 1 high-pass, or 2 band-pass.", integer),
    }
    Effect compressor {
        threshold_db("dB", -60., 0., -18., "Sets the level where peaks begin getting softer."),
        ratio("ratio", 1., 20., 4., "Controls how strongly loud passages are reduced."),
        attack_ms("ms", 0.1, 200., 10., "Lets a short attack through before gain reduction."),
        release_ms("ms", 5., 3000., 130., "Sets how quickly the level returns after a peak."),
        makeup_db("dB", -12., 24., 0., "Changes the level after compression."),
    }
    Effect saturation {
        drive_db("dB", 0., 36., 6., "Pushes the signal harder into soft saturation."),
        mix("fraction", 0., 1., 0.5, "Blends the saturated tone with the original."),
    }
    Effect delay {
        time_ms("ms", 1., 4000., 320., "Sets the echo spacing when sync is off."),
        sync("switch", 0., 1., 1., "Set to 1 to follow the project tempo.", integer),
        time_beats("beats", 0.015625, 2., 0.5, "Sets echo spacing in quarter-note beats when synced."),
        feedback("fraction", 0., 0.96, 0.35, "Feeds echoes back for more repeats."),
        mix("fraction", 0., 1., 0.25, "Blends the echoes with the original."),
    }
    Effect reverb {
        size("fraction", 0., 1., 0.65, "Changes the room dimensions and spacing of reflections."),
        decay_s("s", 0.15, 14., 2.8, "Sets how long the reverberation takes to fade by about 60 dB."),
        damping("fraction", 0., 1., 0.42, "Softens the high end of successive reflections."),
        mix("fraction", 0., 1., 0.24, "Blends the room tail with the original; use 1 on a return."),
    }
    Effect modulation {
        mode("mode", 0., 2., 0., "Select 0 chorus, 1 flanger, or 2 phaser.", integer),
        rate_hz("Hz", 0.02, 8., 0.4, "Sets how quickly the sound sweeps."),
        depth("fraction", 0., 1., 0.55, "Widens the pitch movement or filter sweep."),
        mix("fraction", 0., 1., 0.45, "Blends the moving sound with the original."),
    }
    Effect limiter {
        ceiling_db("dB", -30., 0., -1., "Caps the absolute sample peak on both channels."),
        release_ms("ms", 5., 3000., 90., "Sets how quickly gain recovers after limiting."),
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
    std::array::from_fn(|c| dry[c] + (wet[c] - dry[c]) * mix as f32)
}

#[cfg(test)]
mod tests;
