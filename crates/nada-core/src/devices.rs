//! The public parameter registry. A row defines both its TOML name and its DSP slot.
pub mod bansuri;
pub mod bridge;
pub mod chimera;
mod distilled_dna;
mod e8;
mod effects;
pub mod experimental;
pub mod guitar;
mod instruments;
pub mod kala;
pub mod kit;
pub mod neural_amp;
mod prism;
pub mod sacred;
mod scanned;
mod sinc;
pub(crate) mod sub808;
pub mod tanpura;
pub(crate) use e8::RAMP_FRAMES as E8_RAMP_FRAMES;
pub(crate) use effects::Effect;
pub use effects::{EqResponse, neural_amp_params};
pub(crate) use instruments::Instrument;
pub use instruments::{
    bansuri_params, chimera_params, guitar_params, kala_params, kit_params, tanpura_params,
};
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
    pub description: &'static str,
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

    pub fn supports_sidechain(&self) -> bool {
        matches!(self.name, "compressor" | "symbiosis" | "bridge")
    }
}

macro_rules! control {
    () => { $crate::devices::Control::Continuous };
    (integer) => { $crate::devices::Control::Stepped };
    (switch) => { $crate::devices::Control::Switch };
    (log) => { $crate::devices::Control::Continuous };
    ([$($word:literal),+]) => { $crate::devices::Control::Choice(&[$($word),+]) };
}
macro_rules! scale {
    (log) => {
        $crate::devices::Scale::Logarithmic
    };
    ($($rest:tt)*) => {
        $crate::devices::Scale::Linear
    };
}
macro_rules! devices {
    ($( $category:ident $device:ident $description:literal { $( $knob:ident ($unit:literal, $min:expr, $max:expr, $default:expr, $desc:literal $(, $style:tt)? ) ),* $(,)? } )*) => {
        // Knob modules share their device's name. A DSP module of the same name
        // (such as `chimera`) shadows the glob import; reach its knobs as `knobs::chimera`.
        pub(crate) mod knobs { $(pub(crate) mod $device {
            use $crate::devices::{Category, Param, Spec};
            // Field names are also the indices DSP uses to read the parameter block.
            #[allow(non_camel_case_types, dead_code)]
            pub(crate) enum Slot { $( $knob ),* }
            pub(crate) const SPEC: Spec = Spec {
                category: Category::$category, name: stringify!($device), description: $description, params: &[$(Param {
                    name: stringify!($knob), unit:$unit, min:$min, max:$max, default:$default,
                    description:$desc, control:control!($($style)?), scale:scale!($($style)?),
                }),*],
            };
        })* }
        use knobs::*;
        static DEVICES: &[Spec] = &[$(knobs::$device::SPEC),*];
    }
}

devices! {
    Strip mixer "Set the level and stereo balance of a channel." {
        gain_db("dB", -96., 24., 0., "Sets the output level after the insert effects."),
        pan("balance", -1., 1., 0., "Moves the stereo balance from left to right."),
        mute("switch", 0., 1., 0., "Silences this channel.", switch),
        solo("switch", 0., 1., 0., "Isolates this channel.", switch),
    }
    Strip space "Position a sound around the listener." {
        angle_deg("degrees", -180., 180., 0., "Turn from front towards the right ear with positive angles."),
        height_deg("degrees", -60., 90., 0., "Raise the sound above ear level."),
        distance_m("m", 0.25, 12., 1., "Place the source at this distance from the listener.", log),
        orbit("fraction", 0., 1., 0., "Carry the sound in a smooth orbit around the head."),
        doppler("fraction", 0., 1., 0., "Couple radial movement to pitch."),
    }
    Strip pad "Shape a single playable hit in a drum instrument." {
        gain_db("dB", -96., 24., 0., "Sets the level of this drum hit."),
        pitch_semitones("semitones", -36., 36., 0., "Raises or lowers the pitch of this hit."),
        pan("balance", -1., 1., 0., "Places this hit to the left or right."),
        decay_ms("ms", 0., 10000., 0., "Shortens the hit with a falling envelope. Zero plays the whole sample.", log),
        choke_group("group", 0., 16., 0., "Silences earlier hits in the same group. Zero leaves them ringing.", integer),
    }
    Strip send "Feed a copy of the channel into a shared return." {
        gain_db("dB", -96., 12., 0., "Sets how much of the channel reaches this return."),
    }
    Instrument sampler "Play a recording at different pitches, with optional looping." {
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
    Instrument drums "Play a separate recorded hit from each mapped pad." {
        gain_db("dB", -96., 24., 0., "Raises or lowers the whole kit; hits play through to their end."),
    }
    Instrument texture "Scatter parts of a recording into a cloud of grains." {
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
    Instrument sub808 "Monophonic sine bass with a pitched attack, overlapping slides and asymmetric harmonics." {
        glide_ms("ms", 0., 400., 85., "Time for an overlapping note to reach its pitch.", log),
        punch("%", 0., 1., 0.5, "Sets the depth and duration of the falling attack pitch."),
        grit("%", 0., 1., 0.35, "Drives the enveloped sine into even and odd harmonics."),
        release_ms("ms", 40., 2400., 360., "Time for the released bass to fall by 60 dB.", log),
    }
    Instrument synth "Blend oscillators and shape their overtones with a filter." {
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
    Instrument chimera "Morph the colour, noise and attack of four sound sources." {
        morph_x("fraction", 0., 1., 0.5, "Moves the morph point from the left corners (A, C) to the right corners (B, D)."),
        morph_y("fraction", 0., 1., 0.5, "Moves the morph point from the top corners (A, B) to the bottom corners (C, D)."),
        attack_graft("fraction", 0., 1., 0., "Lends the attack of attack_corner to the morphed body, e.g. a pluck onset on a choir."),
        attack_corner("corner", 0., 4., 1., "Chooses which corner lends its attack; morph keeps the hybrid's own onset.", ["morph", "a", "b", "c", "d"]),
        body_warp("warp", -1., 1., 0., "Bends the partials off the harmonic series: negative squeezes them like a gong, positive stretches them like a bell."),
        formant_shift("semitones", -24., 24., 0., "Moves the vowel-like spectral envelope without changing the pitch."),
        breath("fraction", 0., 1., 0.35, "Sets the amount of filtered noise; 0.35 keeps each corner's own balance of air."),
        orbit_rate_hz("Hz", 0., 8., 0.25, "Sets how many laps per second the morph point travels around its center.", log),
        orbit_depth("fraction", 0., 1., 0., "Sets how far the morph point wanders; 1 reaches the whole pad. Zero holds it still."),
        orbit_shape("shape", 0., 4., 1., "Chooses the path the morph point walks by itself.", ["off", "lissajous", "figure8", "drift", "chaos"]),
        mutate("fraction", 0., 1., 0., "Lets every partial drift in pitch and level by itself, so no two notes are alike."),
        stereo_spread("fraction", 0., 1., 0.55, "Leans odd and even harmonics and noise bands to opposite sides."),
        attack_ms("ms", 0., 5000., 2., "Fades each note in from silence.", log),
        decay_ms("ms", 0., 10000., 300., "Sets the fall from the attack peak to the held level.", log),
        sustain("fraction", 0., 1., 1., "Sets the level while the key stays down."),
        release_ms("ms", 0., 10000., 260., "Sets how long a released note fades.", log),
        cutoff_hz("Hz", 80., 20000., 16000., "Darkens or brightens the whole hybrid.", log),
        resonance("Q", 0.5, 8., 0.707, "Brings out the frequencies around the cutoff."),
        glide_ms("ms", 0., 1000., 0., "Slides into a note from the pitch of the one before.", log),
        faces("bands", 0., 64., 0., "Splits envelope from fine structure across N bands (0 off; 2=wood/rhythm wins, 8+=voice/envelope surfaces).", integer),
    }
    Instrument kala "Strike a pool of resonant bodies whose rhythm evolves." {
        law("law", 0., 4., 0., "Chooses how time is organized: cycle counts a returning pulse that lands home on beat one, weave interlocks cross-rhythms, drop lets stones bounce until rhythm blurs into pitch, swarm lets the nodes flock, mycelium sends signals that slow time where they arrive.", ["cycle", "weave", "drop", "swarm", "mycelium"]),
        matter("matter", 0., 7., 0., "Chooses what is struck: skin thumps, wood knocks, bronze rings inharmonic, obsidian clicks dark and glassy, water drips with a rising pitch, ice glitters bright and brittle, tabla rings with clear pitched harmonics and bass bend, clay resonates like a warm clay pot.", ["skin", "wood", "bronze", "obsidian", "water", "ice", "tabla", "clay"]),
        cohesion("fraction", 0., 1., 0.6, "Pulls the six swarm nodes toward one shared pulse; low values let each drift in its own time."),
        tension("fraction", 0., 1., 0.45, "Raises the stakes: more closing turns in cycle, denser cross-ratios in weave, stiffer bounces in drop, livelier signals in mycelium."),
        body("fraction", 0., 1., 0.55, "Sets the size of the struck body: larger rings longer, darker and with a heavier sub."),
        alive("fraction", 0., 1., 0.65, "Lets every strike differ in place, timing and tone so no two hits match; above half it also morphs the matter."),
        speed_hz("Hz", 0.25, 16., 2., "Sets the base pulse of the autonomous rhythm in strikes per second.", log),
        density("fraction", 0., 1., 0.55, "Sets how many possible strikes and seeds sound; zero leaves only played notes and stones."),
        sub_weight("fraction", 0., 1., 0.45, "Adds a sine an octave below each strike so the low nodes land in the chest."),
        pocket_sway("fraction", 0., 1., 0.35, "Lets strikes lean ahead of or behind the grid; alive sets how far it wanders."),
        pitch_hz("Hz", 40., 880., 110., "Tunes the root of the six nodes; each node sits on a fixed ratio above or below it.", log),
        decay_ms("ms", 30., 3000., 420., "Sets how long each strike rings.", log),
        autonomous("switch", 0., 1., 1., "Lets Kala play by itself while the transport runs. Off, it only answers notes and stones.", switch),
        tegenstem("", 0., 3., 0., "Sets the pulse relative to transport BPM: free Hz, one cycle in four beats, three across two bars, or three in two beats.", ["vrij", "1/4", "3/8", "3/2"]),
    }
    Instrument guitar "Excite a physical string and hear the wood and bridge respond." {
        style("style", 0., 3., 0., "Chooses the string world: twinkly Midwest Emo clean electric, sharp Japanese shamisen, warm indie bass, or aggressive overdriven Midwest Emo / post-hardcore pickup bite.", ["midwest_emo", "shamisen", "warm_bass", "emo_drive"]),
        pick_pos("fraction", 0.05, 0.5, 0.22, "Moves the pluck point from bridge snap toward warm neck chime."),
        twang("fraction", 0., 1., 0.55, "Brings out single-coil chime, emo upper-mid snarl, or shamisen sawari."),
        ring("fraction", 0., 1., 0.35, "Excites sympathetic FACGCE open-string halo resonance."),
        damping("fraction", 0., 1., 0.32, "Warms or palm-mutes the upper string harmonics."),
        body_res("fraction", 0., 1., 0.45, "Adds wooden body and pickup warmth."),
        decay_ms("ms", 150., 8000., 2400., "Sets how long each plucked string sustains.", log),
        cutoff_hz("Hz", 200., 18000., 9500., "Rolls off top-end sparkle.", log),
        stereo_width("fraction", 0., 1., 0.42, "Spreads high and low strings gently across the stereo field."),
        voicing("voicing", 0., 5., 0., "Shapes each note into a single string or a strummed Midwest Emo open-tuning chord (FACGCE maj9, DAEAC#E add9, yearning m11, biting maj7/min2 cluster, or sub+overtone wall).", ["single", "facgce_maj9", "daeac_add9", "emo_m11", "cluster_bite", "overtone_wall"]),
        strum_ms("ms", 0., 80., 20., "Rakes the pick across chord strings with alternating down/up strokes."),
        grit("fraction", 0., 1., 0., "Adds warm asymmetric pre-amp crunch so maj7/add9 intervals snarl richly into neural_amp."),
    }
    Instrument bansuri "Shape the air and sliding pitch of a bamboo flute." {
        style("style", 0., 1., 0., "Chooses Indian bamboo bansuri warmth or darker breathy Japanese shakuhachi.", ["bansuri", "shakuhachi"]),
        breath("fraction", 0., 1., 0.38, "Blends continuous woody bamboo air into the tone."),
        chiff("fraction", 0., 1., 0.45, "Sets the airy embouchure puff at note onset."),
        meend_ms("ms", 0., 1500., 110., "Sets the continuous legato pitch-glide (meend) time between overlapping notes.", log),
        vibrato_rate_hz("Hz", 1., 10., 4.8, "Sets the natural breath vibrato speed.", log),
        vibrato_depth("fraction", 0., 1., 0.32, "Sets how deeply the held tone sways in pitch and breath."),
        vibrato_delay_ms("ms", 0., 1200., 240., "Waits this long after onset before vibrato blooms.", log),
        overblow("fraction", 0., 1., 0.35, "Opens upper bamboo harmonics on stronger velocity."),
        warmth("fraction", 0., 1., 0.55, "Adds woody bore warmth and intimate stereo room air."),
        attack_ms("ms", 5., 800., 55., "Sets how softly each breath enters.", log),
        release_ms("ms", 20., 3000., 280., "Sets how smoothly the bamboo note fades.", log),
    }
    Instrument scanned "Read a slowly flexing, bowed loop of string at the pitch of each key." {
        tension("fraction", 0., 1., 0.45, "Tightens the coupling between neighbouring masses so the pluck travels faster."),
        damping("fraction", 0., 1., 0.35, "Slows the motion and softens ripples in the string."),
        excite("fraction", 0., 1., 0.40, "Adds continuous bow pressure while a key is held."),
        gravity("fraction", 0., 1., 0.30, "Pulls each point back toward its resting position."),
        attack_ms("ms", 0., 2000., 9., "Sets how gently the pickup fades in.", log),
        decay_ms("ms", 0., 3000., 280., "Sets the time from the strike to the held level.", log),
        sustain("fraction", 0., 1., 0.78, "Sets the pickup level of a held note."),
        release_ms("ms", 0., 4000., 560., "Sets how long the pickup hears the unbowed string.", log),
        glide_ms("ms", 0., 1600., 0., "Glides to the next pickup pitch in this time.", log),
    }
    Instrument kielwater "Sla het brons aan met de terugkerende watergolf." {
        waterline("fraction", 0., 1., 0.62, "Meer water buigt de bovenrand mee met de terugkerende golf."),
        slosh_hz("Hz", 0.35, 1.4, 0.72, "Laat de golf sneller of trager terugrollen."),
        beat_scale("ratio", 0., 2., 1., "Versnel de zweving tussen de twee helften van elke schaaltoon."),
        release_ms("ms", 300., 9000., 3200., "Laat het brons langer zingen na je aanslag.", log),
        tuning("mode", 0., 3., 1., "Kies de toonladder en het bijbehorende frequentieanker.", ["eigen_toon","nada_yoga","kosmisch_octaaf","klankschaal_cb"]),
        root("root", 0., 239., 0., "Kies de beginster voor het klanklichaam.", integer),
        target_root("root", 0., 239., 147., "Kies de ster waar de klank naartoe glijdt.", integer),
        morph("fraction", 0., 1., 0., "Glijd tussen twee sterren terwijl de klank doorzingt."),
        mirror("switch", 0., 1., 0., "Laat de klank midden tussen spiegelsterren verstillen.", switch),
        strike_position("fraction", 0., 1., 0.35, "Raak de warme buik of de heldere rand."),
        rub_drive("fraction", 0., 1., 0., "Strijk in een kring langs de rand."),
        damp("fraction", 0., 1., 0., "Leg je hand op de trillende schaal."),
        side("position", -1., 1., 1., "Raak de linker- of rechterkant van het water."),
        profile("material", 0., 3., 0., "Kies de gemeten bronzen schaal, zachte gong of gesynthetiseerd kristal.", ["tibetan_large_bronze","tibetan_bright_bronze","soft_bronze_gong","synthetic_crystal_halo"]),
        natural_beat_scale("switch", 0., 1., 0., "Laat de zwevingssnelheid meestijgen met de speeltoon.", switch),
    }
    Instrument kantelglas "Kantel een akkoord tussen twee glanzende glasranden." {
        tilt_deg("degrees", 0., 360., 18., "Draai de glasrand door het stereobeeld."),
        double_edge("fraction", 0., 1., 0.55, "Trek de twee glastonen van elke rand uit elkaar."),
        pickup("fraction", 0., 1., 0.65, "Luister onder een andere hoek naar het trillende glas."),
        release_ms("ms", 250., 4000., 1600., "Laat de glans langer naklinken.", log),
        tuning("mode", 0., 3., 1., "Kies de toonladder en het bijbehorende frequentieanker.", ["eigen_toon","nada_yoga","kosmisch_octaaf","klankschaal_cb"]),
        root("root", 0., 239., 0., "Kies de beginster voor het klanklichaam.", integer),
        target_root("root", 0., 239., 147., "Kies de ster waar de klank naartoe glijdt.", integer),
        morph("fraction", 0., 1., 0., "Glijd tussen twee sterren terwijl de klank doorzingt."),
        mirror("switch", 0., 1., 0., "Laat de klank midden tussen spiegelsterren verstillen.", switch),
        strike_position("fraction", 0., 1., 0.35, "Raak de warme buik of de heldere rand."),
        rub_drive("fraction", 0., 1., 0., "Strijk in een kring langs de rand."),
        damp("fraction", 0., 1., 0., "Leg je hand op de trillende schaal."),
        side("position", -1., 1., 1., "Raak de linker- of rechterkant van het water."),
    }
    Instrument mondzijde "Strijk een klinker en laat je lippen sluiten op de uitklank." {
        mouth("fraction", 0., 1., 0.4, "Vorm met je mond een vloeiende oe, oo, aa, ee of ie."),
        bow_point("fraction", 0.12, 0.42, 0.22, "Verschuif de strijkplek en hoor andere boventonen oplichten."),
        lips_ms("ms", 35., 180., 95., "Sluit je lippen van klinker naar een zachte m."),
        breath("fraction", 0., 0.25, 0.055, "Meng adem langs de gestreken snaar."),
        tuning("mode", 0., 3., 1., "Kies de toonladder en het bijbehorende frequentieanker.", ["eigen_toon","nada_yoga","kosmisch_octaaf","klankschaal_cb"]),
        root("root", 0., 239., 0., "Kies de beginster voor het klanklichaam.", integer),
        target_root("root", 0., 239., 147., "Kies de ster waar de klank naartoe glijdt.", integer),
        morph("fraction", 0., 1., 0., "Glijd tussen twee sterren terwijl de klank doorzingt."),
        mirror("switch", 0., 1., 0., "Laat de klank midden tussen spiegelsterren verstillen.", switch),
        strike_position("fraction", 0., 1., 0.35, "Raak de warme buik of de heldere rand."),
        rub_drive("fraction", 0., 1., 0., "Strijk in een kring langs de rand."),
        damp("fraction", 0., 1., 0., "Leg je hand op de trillende schaal."),
        side("position", -1., 1., 1., "Raak de linker- of rechterkant van het water."),
        articulation("shape", 0., 5., 0., "Kies het aanzetten en openen van de gezongen klinker.", ["lam","vam","ram","yam","ham","om"]),
    }
    Instrument na_je_hand "Til je hand op en hoor de grondtoon in de boventonen doorzingen." {
        transfer_s("s", 0.12, 2.8, 0.65, "Geef bij het vasthouden meer klank aan de boventonen.", log),
        lift_ms("ms", 35., 240., 90., "Laat de grondtoon wegglijden zodra je je hand licht."),
        release_ms("ms", 600., 9000., 3600., "Laat het hoge nabeeld langer hangen.", log),
        silk("fraction", 0., 1., 0.52, "Vouw de hoogste boventonen zacht in elkaar."),
        tuning("mode", 0., 3., 1., "Kies de toonladder en het bijbehorende frequentieanker.", ["eigen_toon","nada_yoga","kosmisch_octaaf","klankschaal_cb"]),
        root("root", 0., 239., 0., "Kies de beginster voor het klanklichaam.", integer),
        target_root("root", 0., 239., 147., "Kies de ster waar de klank naartoe glijdt.", integer),
        morph("fraction", 0., 1., 0., "Glijd tussen twee sterren terwijl de klank doorzingt."),
        mirror("switch", 0., 1., 0., "Laat de klank midden tussen spiegelsterren verstillen.", switch),
        strike_position("fraction", 0., 1., 0.35, "Raak de warme buik of de heldere rand."),
        rub_drive("fraction", 0., 1., 0., "Strijk in een kring langs de rand."),
        damp("fraction", 0., 1., 0., "Leg je hand op de trillende schaal."),
        side("position", -1., 1., 1., "Raak de linker- of rechterkant van het water."),
    }
    Instrument tanpura "Physical-model four-string living ground tone with warm bridge shimmer." {
        tuning("choice", 0., 2., 0., "Tunes the first string to the low fifth, fourth or leading tone just below the two middle ground-tone strings.", ["sa_pa", "sa_ma", "sa_ni"]),
        jawari("", 0., 1., 0.62, "Opens the curved bridge shimmer into a brighter bloom of upper harmonics."),
        jiva_gap("", 0.06, 0.34, 0.16, "Sets how far the thread sits from the strings, shaping how the bloom evolves."),
        cycle_s("s", 2.8, 10.0, 5.6, "Sets the duration of a four-string plucking cycle."),
        sympathy("", 0., 1., 0.45, "Lets a plucked string excite matching overtones on the other strings."),
        breath("", 0., 1., 0.35, "Sets the depth of the ten-second breathing swell."),
        warmth("", 0., 1., 0.58, "Brings out the low and mid resonances of the gourd."),
        cutoff_hz("Hz", 1800., 11000., 6200., "Softens the highest overtones.", log),
        spread("", 0., 1., 0.34, "Spreads the upper harmonics while keeping the low strings centered."),
        autonomous("switch", 0., 1., 1., "Plucks by itself while transport runs. With this off, only held notes start a cycle.", switch),
    }
    Instrument kit "Play a collection of resonant drums and percussion bodies." {
        style("style", 0., 8., 0., "Chooses the percussion world: midwest_emo, imagine_lovers, naruto_taiko, indian_sacred (Tabla Bayan/Dayan, Mridangam, Ghatam, Dhol, Kanjira, Ghungroo), neural_ritual (evolving 6-neuron reservoir kit), psy_shpongle, nacht_808 (trap snare and clap flam), fluister_groove (warm wood), or metaal_en_glas (tight drill hats and glass).", ["midwest_emo", "imagine_lovers", "naruto_taiko", "indian_sacred", "neural_ritual", "psy_shpongle", "nacht_808", "fluister_groove", "metaal_en_glas"]),
        punch("fraction", 0., 1., 0.62, "Adds transient snap and chest weight."),
        tone("tone", -1., 1., 0., "Tilts the whole kit darker (negative) or brighter (positive)."),
        snare_wire("fraction", 0., 1., 0.55, "Sets snare wire sizzle and clap air."),
        room("fraction", 0., 1., 0.32, "Blends natural stereo drum-room reflections."),
        taiko_depth("fraction", 0., 1., 0.65, "Sets the low-end boom of O-Daiko (MIDI 74, or 50 in naruto_taiko), Tabla Bayan (58), and Dhol (65)."),
        neural_morph("fraction", 0., 1., 0.25, "Engages the 6-neuron Echo-State percussion reservoir so hits breathe, saturate, and evolve organically across bars."),
        gain_db("dB", -24., 18., 0., "Sets the overall kit level."),
        clip("%", 0., 1., 0., "Rounds drum peaks above a soft knee. Zero bypasses the clipper."),
    }
    Effect drum_clip "Round the combined peaks of kick and bass on a drum return or master." {
        clip("%", 0., 1., 0., "Rounds peaks above a soft knee while leaving quieter hits at their original level."),
    }
    Effect eq "Give selected frequency regions more or less presence." {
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
    Effect filter "Darken, thin or isolate part of the spectrum." {
        cutoff_hz("Hz", 20., 22000., 3500., "Moves the filter edge up or down.", log),
        resonance("Q", 0.5, 12., 0.707, "Emphasizes frequencies around the edge."),
        mode("mode", 0., 2., 0., "Pass lows, highs or a band around the cutoff.", ["low_pass", "high_pass", "band_pass"]),
    }
    Effect compressor "Shape the distance between the loud and quiet parts of a sound." {
        threshold_db("dB", -60., 0., -18., "Sets the level where peaks begin getting softer."),
        ratio("ratio", 1., 20., 4., "Controls how strongly loud passages are reduced."),
        attack_ms("ms", 0.1, 200., 10., "Lets a short attack through before gain reduction.", log),
        release_ms("ms", 5., 3000., 130., "Sets how quickly the level returns after a peak.", log),
        makeup_db("dB", -24., 24., 0., "Changes the level after compression."),
        knee_db("dB", 0., 24., 0., "Softens the transition into gain reduction."),
        mix("fraction", 0., 1., 1., "Blends the compressed signal with the original."),
        sc_hp_hz("Hz", 0., 400., 80., "Sidechain high-pass to stop sub-bass pumping.", log),
    }
    Effect saturation "Round peaks and add overtones by driving the signal." {
        drive_db("dB", 0., 36., 6., "Pushes the signal harder into distortion."),
        mix("fraction", 0., 1., 0.5, "Blends the saturated tone with the original."),
        character("mode", 0., 3., 0., "Chooses how the peaks break up.", ["tape", "tube", "hard_clip", "fold"]),
        tone_hz("Hz", 100., 22000., 22000., "Rolls off brightness after distortion. Maximum leaves it open.", log),
    }
    Effect delay "Repeat gestures in time and place the echoes across stereo." {
        time_ms("ms", 1., 4000., 320., "Sets the echo spacing when sync is off.", log),
        sync("switch", 0., 1., 1., "Locks the echo spacing to the project tempo.", switch),
        time_beats("beats", 0.015625, 2., 0.5, "Sets echo spacing in quarter-note beats when synced."),
        feedback("fraction", 0., 0.96, 0.35, "Feeds echoes back for more repeats."),
        mix("fraction", 0., 1., 0.25, "Blends the echoes with the original."),
        ping_pong("switch", 0., 1., 0., "Sends successive repeats to alternating sides.", switch),
        feedback_cutoff_hz("Hz", 20., 22000., 22000., "Darkens each repeat. Maximum leaves it clear.", log),
        freeze("switch", 0., 1., 0., "Holds the delay buffer in an infinite loop.", switch),
    }
    Effect reverb "Let a sound continue in a space after the source goes quiet." {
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
    Effect modulation "Move the sound with a cyclic, time-varying delay." {
        mode("mode", 0., 4., 0., "Choose a moving double, comb sweep, phase sweep, ring mod or frequency shift.", ["chorus", "flanger", "phaser", "ring_mod", "freq_shift"]),
        rate_hz("Hz", 0.02, 2000., 0.4, "Sets how quickly the sound sweeps or carrier rate for ring_mod.", log),
        depth("fraction", 0., 1., 0.55, "Widens the pitch movement, filter sweep or modulation depth."),
        mix("fraction", 0., 1., 0.45, "Blends the moving sound with the original."),
        feedback("fraction", -0.95, 0.95, 0.2, "Feeds the moving signal back for a deeper sweep."),
        shift_hz("Hz", -500., 500., 0., "Linear frequency shift in Hz for freq_shift mode."),
    }
    Effect width "Change how far the sides of the stereo image spread." {
        width("ratio", 0., 2., 1., "Sets stereo spread. Zero centers the entire signal."),
        mono_below_hz("Hz", 0., 2000., 0., "Centers bass below this frequency. Zero preserves stereo bass.", log),
    }
    Effect limiter "Catch peaks above the ceiling and protect the output." {
        ceiling_db("dB", -30., 0., -1., "Caps the absolute sample peak on both channels."),
        release_ms("ms", 5., 3000., 90., "Sets how quickly gain recovers after limiting.", log),
    }
    Effect neural_amp "Blend two modelled amplifiers and let the speaker shape the result." {
        input_db("dB", -24., 24., 0., "Drives the signal harder into both amp models."),
        morph("fraction", 0., 1., 0., "Blends from model_a (0) to model_b (1) inside the neural stages."),
        route("route", 0., 2., 0., "Runs the two amps side by side, one into the other, or ring-crossed.", ["parallel", "series", "ring_cross"]),
        sag("fraction", 0., 1., 0.15, "Lets loud playing pull the supply down, so the amp breathes and compresses like tubes."),
        mutate("fraction", 0., 1., 0., "Bends the circuit: shifts neural biases and sputters the gates for broken, living tones."),
        feedback("fraction", 0., 0.92, 0., "Lets the driven speaker bloom and sustain while an instrument is sounding."),
        cabinet("cabinet", 0., 5., 1., "Chooses the speaker the amp plays into.", ["off", "open_1x12", "vintage_4x12", "tiny_radio", "cathedral_horn", "glass_resonator"]),
        tone("tone", -1., 1., 0., "Tilts the voicing darker (negative) or brighter (positive)."),
        output_db("dB", -24., 24., 0., "Sets the level after the amp and cabinet."),
        mix("fraction", 0., 1., 1., "Blends the amp with the original."),
    }
    Effect memory "Hold traces of earlier sound and bring them back into the present." {
        forgetting("fraction", 0., 1., 0.55, "Turns familiar, repeated material into a soft, darkened haze."),
        vividness("fraction", 0., 1., 0.65, "Makes surprising new sounds recur bright, wide and present."),
        drift_cents("cents", 0., 80., 18., "Lets each recollection wander in pitch, like a fading memory."),
        span_ms("ms", 120., 2400., 680., "Sets how far back the four recollections reach.", log),
        mix("fraction", 0., 1., 0.5, "Blends the remembered sound with the original."),
    }
    Effect gravity "Warp the pitch and motion of passing sound." {
        mass("fraction", 0., 1., 0.6, "Sets how strongly loud bass pulls the six frequency bands toward the center."),
        orbit("fraction", 0., 1., 0.45, "Sets the swing of each band around its anchor in the stereo field."),
        doppler("fraction", 0., 1., 0.5, "Bends the pitch of moving bands as they fall in and slingshot out."),
        damping("fraction", 0.05, 1., 0.35, "Calms the orbits; low values keep bands circling long after a hit."),
        mix("fraction", 0., 1., 0.7, "Blends the orbiting bands with the original."),
    }
    Effect erosion "Wear away the signal with texture, grit and filtering." {
        material("material", 0., 3., 1., "Chooses how the sound weathers: rust crackles, frost glitters, wind hollows, moss softens.", ["rust", "frost", "wind", "moss"]),
        age("fraction", 0., 1., 0.35, "Sets the weathering the sound carries even when quiet."),
        exposure("fraction", 0., 1., 0.6, "Sets how quickly loud playing wears the sound down further."),
        heal("fraction", 0., 1., 0.35, "Sets how quickly the sound recovers in quiet passages."),
        mix("fraction", 0., 1., 0.55, "Blends the weathered sound with the original."),
    }
    Effect mirror "Reflect the signal into a shifting companion." {
        fold_ms("ms", 60., 1600., 380., "Sets the length of each palindrome folded around an onset.", log),
        sensitivity("fraction", 0., 1., 0.55, "Sets how readily an onset triggers a new fold."),
        antimatter("fraction", 0., 1., 0.4, "Adds a frequency-shifted shadow of each reflection."),
        glide("glide", -1., 1., 0., "Glides each reflection's pitch down (negative) or up (positive) and back."),
        mix("fraction", 0., 1., 0.55, "Blends the reflections with the original."),
    }
    Effect symbiosis "Let another sound steer the movement of this one." {
        bond("bond", 0., 2., 1., "Chooses how this track lives with its sidechain partner: hunting it, resonating with it, or feeding on its onsets.", ["predator", "mutual", "parasite"]),
        metabolism("fraction", 0.05, 1., 0.45, "Sets how fast the predator-prey populations rise and fall."),
        appetite("fraction", 0., 1., 0.6, "Sets how strongly the partner track drives this one."),
        resonance("fraction", 0., 1., 0.55, "Sets the ring of the formants, sympathetic strings and carrier."),
        mix("fraction", 0., 1., 0.6, "Blends the living ecosystem with the original."),
    }
    Effect e8 "Morph a recording or instrument through 240 E8 resonance worlds." {
        root("root ID", 0., 239., 0., "Selects the starting E8 root.", integer),
        morph("fraction", 0., 1., 0., "Moves from the root to the target. Opposite roots pass through the untouched sound."),
        turing("fraction", 0., 1., 0.30, "Sets the strength of the evolving spectral comb."),
        chimera("fraction", 0., 1., 0.35, "Sets the depth of core and halo phase coupling."),
        mix("fraction", 0., 1., 0.55, "Adds the resonance changes to the original. Zero passes the input through exactly."),
        target_root("root ID", 0., 239., 0., "Selects the destination E8 root.", integer),
        drift("fraction", 0., 1., 0.15, "Sets slow excursions along the Coxeter clock and reinforced neighboring paths."),
        memory("fraction", 0., 1., 0.40, "Sets how much the last three spectral notes answer a returning pitch."),
        gain_db("dB", -12., 12., 0., "Trims the output while the resonance is active."),
    }
    Effect prism "Separate a sound into partials, bend their pitches and leave a crystalline afterglow." {
        sieve("fraction", 0., 1., 0.45, "Narrow the spectrum toward its eight strongest partials."),
        smear("fraction", 0., 1., 0.35, "Let fading partials linger after the attack."),
        warp("fraction", -1., 1., 0., "Draw partials down or fan them upward while keeping their phase relationships."),
        mix("fraction", 0., 1., 0.65, "Blend the crystal rays with the time-aligned original."),
    }
    Effect bridge "Couple a sound to a resonant wooden bridge and damp it on release." {
        contact("fraction", 0., 1., 0.35, "Presses the vibrating body into a curved bridge for a woody buzz."),
        felt_release("fraction", 0., 1., 0.45, "Damps one body as input falls away, letting its partner ring through."),
        wear("fraction", 0., 1., 0.40, "Softens upper modes under hard strikes and recovers in the quiet."),
        saturate_2to1("fraction", 0., 1., 0.30, "Moves energy from a strong upper mode down into its lower partner."),
        mix("fraction", 0., 1., 0.55, "Blends the contact and aftersound into the input."),
        curve("fraction", 0., 1., 0.45, "Sets how gently the curved contact takes hold."),
        threshold("fraction", 0., 1., 0.42, "Widens the contact gap and raises the threshold for mode transfer."),
        material("material", 0., 4., 0., "Sets the detuning, ring and edge of the vibrating bodies.", ["wood", "glass", "bone", "spring", "water"]),
        pitch_hz("Hz", 40., 2000., 220., "Tunes the fundamental of the paired bodies.", log),
    }
}

/// All registered instruments, effects, and strip controls.
pub fn all() -> &'static [Spec] {
    DEVICES
}

pub fn specs() -> &'static [Spec] {
    all()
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
